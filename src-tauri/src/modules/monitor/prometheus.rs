use std::fmt::{Display, Write as _};
use std::io::{self, Read, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use crate::core::error::{AppError, ErrorCode};
use crate::core::stoppable_thread::{StopSignal, StoppableThread};
use crate::modules::monitor::types::{
    FpsSample, FpsSnapshot, FpsState, MonitorTelemetryTick, PrometheusStatus,
};

const PROMETHEUS_THREAD_NAME: &str = "caliber-monitor-prometheus";
const MAX_REQUEST_HEADER_BYTES: usize = 8192;
const OVERALL_IO_DEADLINE: Duration = Duration::from_secs(2);
const IO_TIMEOUT_SLICE: Duration = Duration::from_millis(200);
const ACCEPT_POLL_SLICE: Duration = Duration::from_millis(20);
const MIN_STALENESS_WINDOW: Duration = Duration::from_secs(5);

struct CachedTelemetry {
    tick: MonitorTelemetryTick,
    sample_interval_ms: u32,
    received_at: Instant,
}

struct CachedFps {
    snapshot: FpsSnapshot,
    received_at: Instant,
}

#[derive(Default)]
struct PrometheusCacheInner {
    telemetry: Option<CachedTelemetry>,
    fps: Option<CachedFps>,
}

/// Thread-safe snapshot cache backing the localhost Prometheus HTTP exporter.
#[derive(Default)]
pub struct PrometheusCache {
    inner: RwLock<PrometheusCacheInner>,
}

impl PrometheusCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update_telemetry(&self, tick: MonitorTelemetryTick, sample_interval_ms: u32) {
        self.update_telemetry_at(tick, sample_interval_ms, Instant::now());
    }

    pub fn update_telemetry_at(
        &self,
        tick: MonitorTelemetryTick,
        sample_interval_ms: u32,
        received_at: Instant,
    ) {
        if let Ok(mut guard) = self.inner.write() {
            guard.telemetry = Some(CachedTelemetry {
                tick,
                sample_interval_ms,
                received_at,
            });
        }
    }

    pub fn update_fps(&self, fps: FpsSnapshot) {
        self.update_fps_at(fps, Instant::now());
    }

    pub fn update_fps_at(&self, fps: FpsSnapshot, received_at: Instant) {
        if let Ok(mut guard) = self.inner.write() {
            guard.fps = Some(CachedFps {
                snapshot: fps,
                received_at,
            });
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.write() {
            guard.telemetry = None;
            guard.fps = None;
        }
    }

    /// Returns the latest telemetry tick and active FPS sample if the telemetry snapshot is
    /// present and fresher than `max(5s, sample_interval_ms * 3)`.
    pub fn snapshot_if_fresh(
        &self,
        now: Instant,
    ) -> Option<(MonitorTelemetryTick, Option<FpsSample>)> {
        let guard = self.inner.read().ok()?;
        let cached = guard.telemetry.as_ref()?;
        let max_age = MIN_STALENESS_WINDOW.max(Duration::from_millis(
            u64::from(cached.sample_interval_ms).saturating_mul(3),
        ));
        if now.saturating_duration_since(cached.received_at) > max_age {
            return None;
        }

        let active_fps = guard.fps.as_ref().and_then(|cached_fps| {
            if cached_fps.snapshot.enabled
                && matches!(cached_fps.snapshot.status, FpsState::Running)
                && now.saturating_duration_since(cached_fps.received_at) <= max_age
            {
                cached_fps.snapshot.sample.clone()
            } else {
                None
            }
        });

        Some((cached.tick.clone(), active_fps))
    }
}

/// Callback invoked when the Prometheus listener exits due to a fatal OS accept error.
pub type PrometheusErrorCallback = Arc<dyn Fn(PrometheusStatus) + Send + Sync>;

struct RunningFlagGuard {
    flag: Arc<AtomicBool>,
}

impl Drop for RunningFlagGuard {
    fn drop(&mut self) {
        self.flag.store(false, Ordering::SeqCst);
    }
}

fn format_prometheus_bind_error(port: u16, err: &io::Error) -> String {
    if err.kind() == io::ErrorKind::AddrInUse || err.raw_os_error() == Some(10048) {
        format!("Port {port} is already in use by another local process.")
    } else if err.kind() == io::ErrorKind::PermissionDenied || err.raw_os_error() == Some(10013) {
        format!("Permission denied for localhost port {port}. Choose a different port.")
    } else {
        format!("Unable to start local metrics endpoint on port {port}.")
    }
}

fn format_prometheus_listener_error(port: u16) -> String {
    format!("Local metrics endpoint on port {port} stopped unexpectedly.")
}

/// Hardened HTTP/1.1 loopback-only Prometheus `/metrics` server.
pub struct PrometheusServer {
    local_addr: SocketAddr,
    status: Arc<RwLock<PrometheusStatus>>,
    running: Arc<AtomicBool>,
    worker: StoppableThread,
}

impl PrometheusServer {
    pub fn start_with_on_error(
        port: u16,
        cache: Arc<PrometheusCache>,
        on_error: Option<PrometheusErrorCallback>,
    ) -> Result<Self, AppError> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        Self::start_on_with_error(&addr.to_string(), cache, on_error)
    }

    #[cfg(test)]
    pub fn start_on(addr: &str, cache: Arc<PrometheusCache>) -> Result<Self, AppError> {
        Self::start_on_with_error(addr, cache, None)
    }

    fn start_on_with_error(
        addr: &str,
        cache: Arc<PrometheusCache>,
        on_error: Option<PrometheusErrorCallback>,
    ) -> Result<Self, AppError> {
        let parsed: SocketAddr = addr.parse().map_err(|err| {
            AppError::user(ErrorCode::InvalidInput, "Invalid Prometheus bind address")
                .with_detail(format!("address={addr}, error={err}"))
        })?;
        if !parsed.ip().is_loopback() {
            return Err(AppError::user(
                ErrorCode::InvalidInput,
                "Prometheus exporter must bind strictly to a loopback address (127.0.0.1)",
            )
            .with_detail(format!("address={parsed}")));
        }
        Self::start_addr(parsed, cache, on_error)
    }

    fn start_addr(
        addr: SocketAddr,
        cache: Arc<PrometheusCache>,
        on_error: Option<PrometheusErrorCallback>,
    ) -> Result<Self, AppError> {
        let listener = TcpListener::bind(addr).map_err(|err| {
            AppError::unavailable(format_prometheus_bind_error(addr.port(), &err))
                .with_detail(format!("address={addr}, error={err}"))
        })?;
        listener.set_nonblocking(true).map_err(|err| {
            AppError::unavailable(format!(
                "Unable to configure local metrics endpoint on port {}.",
                addr.port()
            ))
            .with_detail(format!("address={addr}, error={err}"))
        })?;
        let local_addr = listener.local_addr().map_err(|err| {
            AppError::unavailable("Unable to determine local metrics endpoint port.")
                .with_detail(err.to_string())
        })?;

        let status = Arc::new(RwLock::new(PrometheusStatus::Listening {
            url: format!("http://{local_addr}/metrics"),
            port: local_addr.port(),
        }));
        let worker_status = Arc::clone(&status);
        let running = Arc::new(AtomicBool::new(true));
        let worker_running = Arc::clone(&running);
        let worker = StoppableThread::new();

        if let Err(err) = worker.replace(PROMETHEUS_THREAD_NAME, move |stop_signal| {
            let _running_guard = RunningFlagGuard {
                flag: worker_running,
            };
            while !stop_signal.is_stopped() {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if let Err(err) = serve_connection(&mut stream, &cache, &stop_signal) {
                            tracing::debug!(error = %err, "Prometheus client request ended");
                        }
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        if stop_signal.wait_timeout(ACCEPT_POLL_SLICE) {
                            break;
                        }
                    }
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(err) => {
                        tracing::warn!(
                            port = local_addr.port(),
                            error = %err,
                            "Prometheus listener failed"
                        );
                        let next_status = PrometheusStatus::Error {
                            message: format_prometheus_listener_error(local_addr.port()),
                            port: local_addr.port(),
                        };
                        if let Ok(mut guard) = worker_status.write() {
                            *guard = next_status.clone();
                        }
                        if let Some(callback) = &on_error {
                            callback(next_status);
                        }
                        break;
                    }
                }
            }
        }) {
            running.store(false, Ordering::SeqCst);
            return Err(err);
        }

        Ok(Self {
            local_addr,
            status,
            running,
            worker,
        })
    }

    #[cfg(test)]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn port(&self) -> u16 {
        self.local_addr.port()
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        self.worker.stop();
        self.running.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = self.status.write() {
            *guard = PrometheusStatus::Disabled;
        }
    }

    pub fn status(&self) -> PrometheusStatus {
        self.status
            .read()
            .map(|guard| guard.clone())
            .unwrap_or(PrometheusStatus::Disabled)
    }
}

impl Drop for PrometheusServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Renders Caliber's telemetry tick and optional active FPS sample in Prometheus
/// exposition format 0.0.4 using `caliber_*` gauge names.
pub fn render_prometheus_metrics(tick: &MonitorTelemetryTick, fps: Option<&FpsSample>) -> String {
    let mut text = String::with_capacity(2048);

    float_gauge_f32(
        &mut text,
        "caliber_cpu_usage_ratio",
        "CPU utilization ratio.",
        Some(tick.cpu.usage_percent / 100.0),
    );
    gauge(
        &mut text,
        "caliber_cpu_frequency_hertz",
        "CPU frequency in hertz.",
        u128::from(tick.cpu.frequency_mhz) * 1_000_000,
    );
    float_gauge_f32(
        &mut text,
        "caliber_cpu_temperature_celsius",
        "CPU temperature in degrees Celsius.",
        tick.cpu.temperature_c,
    );
    float_gauge_f32(
        &mut text,
        "caliber_cpu_power_watts",
        "CPU package power draw in watts.",
        tick.cpu.power_watts,
    );

    float_gauge_f64(
        &mut text,
        "caliber_ram_used_bytes",
        "Used RAM in bytes.",
        Some(tick.ram.used_bytes),
    );
    float_gauge_f64(
        &mut text,
        "caliber_ram_available_bytes",
        "Available RAM in bytes.",
        Some(tick.ram.available_bytes),
    );
    float_gauge_f64(
        &mut text,
        "caliber_ram_total_bytes",
        "Total RAM in bytes.",
        Some(tick.ram.total_bytes),
    );
    float_gauge_f32(
        &mut text,
        "caliber_ram_usage_ratio",
        "RAM utilization ratio.",
        Some(tick.ram.usage_percent / 100.0),
    );
    if let Some(commit) = &tick.ram.commit {
        float_gauge_f64(
            &mut text,
            "caliber_memory_commit_used_bytes",
            "Committed virtual memory in bytes.",
            Some(commit.used_bytes),
        );
        float_gauge_f64(
            &mut text,
            "caliber_memory_commit_limit_bytes",
            "System virtual memory commit limit in bytes.",
            Some(commit.limit_bytes),
        );
        float_gauge_f64(
            &mut text,
            "caliber_memory_commit_peak_bytes",
            "Peak committed virtual memory in bytes since boot.",
            Some(commit.peak_bytes),
        );
        float_gauge_f64(
            &mut text,
            "caliber_memory_system_cache_bytes",
            "Windows system file cache size in bytes.",
            Some(commit.system_cache_bytes),
        );
    }

    if let Some(gpu) = &tick.gpu {
        float_gauge_f32(
            &mut text,
            "caliber_gpu_usage_ratio",
            "GPU utilization ratio.",
            gpu.usage_percent.map(|v| v / 100.0),
        );
        float_gauge_f64(
            &mut text,
            "caliber_gpu_memory_used_bytes",
            "Used GPU memory in bytes.",
            gpu.memory_used_bytes,
        );
        float_gauge_f64(
            &mut text,
            "caliber_gpu_memory_total_bytes",
            "Total GPU memory in bytes.",
            gpu.memory_total_bytes,
        );
        float_gauge_f32(
            &mut text,
            "caliber_gpu_temperature_celsius",
            "GPU temperature in degrees Celsius.",
            gpu.temperature_c,
        );
        float_gauge_f32(
            &mut text,
            "caliber_gpu_hotspot_temperature_celsius",
            "GPU hotspot temperature in degrees Celsius.",
            gpu.hotspot_temperature_c,
        );
        float_gauge_f32(
            &mut text,
            "caliber_gpu_power_watts",
            "GPU power draw in watts.",
            gpu.power_watts,
        );
    }

    if let Some(sample) = fps {
        float_gauge_f32(
            &mut text,
            "caliber_fps_current",
            "Current active game frames per second.",
            Some(sample.fps),
        );
        float_gauge_f32(
            &mut text,
            "caliber_fps_frame_time_ms",
            "Current active game frame time in milliseconds.",
            Some(sample.frame_time_ms),
        );
        float_gauge_f32(
            &mut text,
            "caliber_fps_1_percent_low",
            "1% low frames per second for active game.",
            sample.fps_1_percent_low,
        );
        float_gauge_f32(
            &mut text,
            "caliber_fps_01_percent_low",
            "0.1% low frames per second for active game.",
            sample.fps_01_percent_low,
        );
    }

    float_gauge_f64(
        &mut text,
        "caliber_snapshot_timestamp_seconds",
        "Unix timestamp of the Caliber telemetry snapshot in seconds.",
        Some(tick.timestamp_ms / 1000.0),
    );

    text
}

fn float_gauge_f32(text: &mut String, name: &str, help: &str, value: Option<f32>) {
    if let Some(value) = value.filter(|v| v.is_finite()) {
        gauge(text, name, help, value);
    }
}

fn float_gauge_f64(text: &mut String, name: &str, help: &str, value: Option<f64>) {
    if let Some(value) = value.filter(|v| v.is_finite()) {
        gauge(text, name, help, value);
    }
}

fn gauge(text: &mut String, name: &str, help: &str, value: impl Display) {
    let _ = writeln!(
        text,
        "# HELP {name} {help}\n# TYPE {name} gauge\n{name} {value}"
    );
}

fn serve_connection(
    stream: &mut TcpStream,
    cache: &PrometheusCache,
    stop_signal: &StopSignal,
) -> io::Result<()> {
    // Accepted sockets on Windows can inherit a nonblocking listener's mode.
    stream.set_nonblocking(false)?;

    let (mut status, is_head) = read_route(stream, stop_signal)?;
    if stop_signal.is_stopped() {
        return Ok(());
    }

    let full_body = if status == 200 {
        match cache.snapshot_if_fresh(Instant::now()) {
            Some((tick, fps)) => render_prometheus_metrics(&tick, fps.as_ref()),
            None => {
                status = 503;
                "Caliber telemetry snapshot unavailable or stale.\n".to_string()
            }
        }
    } else {
        format!("{}\n", reason_phrase(status))
    };

    let content_length = full_body.len();
    let wire_body = if is_head { "" } else { full_body.as_str() };
    let content_type = if status == 200 {
        "text/plain; version=0.0.4; charset=utf-8"
    } else {
        "text/plain; charset=utf-8"
    };
    let allow_header = if status == 405 {
        "Allow: GET, HEAD\r\n"
    } else {
        ""
    };

    let response = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {content_length}\r\nConnection: close\r\n{allow_header}\r\n{wire_body}",
        reason_phrase(status),
    );

    let deadline = Instant::now() + OVERALL_IO_DEADLINE;
    let mut remaining = response.as_bytes();
    while !remaining.is_empty() {
        if stop_signal.is_stopped() {
            return Ok(());
        }
        let Some(left) = deadline
            .checked_duration_since(Instant::now())
            .filter(|dur| !dur.is_zero())
        else {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Prometheus response write deadline exceeded",
            ));
        };

        stream.set_write_timeout(Some(left.min(IO_TIMEOUT_SLICE)))?;
        match stream.write(remaining) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "Prometheus client closed connection",
                ));
            }
            Ok(written) => remaining = &remaining[written..],
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                if stop_signal.is_stopped() {
                    return Ok(());
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Prometheus response write deadline exceeded",
                    ));
                }
            }
            Err(err) => return Err(err),
        }
    }

    Ok(())
}

fn read_route(stream: &mut TcpStream, stop_signal: &StopSignal) -> io::Result<(u16, bool)> {
    let deadline = Instant::now() + OVERALL_IO_DEADLINE;
    let mut buffer = [0_u8; MAX_REQUEST_HEADER_BYTES];
    let mut length = 0;

    loop {
        if stop_signal.is_stopped() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Prometheus server stopping",
            ));
        }

        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&buffer[..length]) {
            Ok(httparse::Status::Complete(_)) => {
                let mut content_length = None;
                let mut hosts = 0_usize;

                for header in request.headers.iter() {
                    if header.name.eq_ignore_ascii_case("transfer-encoding") {
                        return Ok((400, false));
                    }
                    if header.name.eq_ignore_ascii_case("host") {
                        hosts += 1;
                        if header.value.is_empty() {
                            return Ok((400, false));
                        }
                    }
                    if header.name.eq_ignore_ascii_case("content-length") {
                        let parsed = std::str::from_utf8(header.value).ok().and_then(|raw| {
                            let trimmed = raw.trim();
                            if trimmed.is_empty()
                                || !trimmed.bytes().all(|byte| byte.is_ascii_digit())
                            {
                                return None;
                            }
                            trimmed.parse::<u64>().ok()
                        });
                        let Some(value) = parsed else {
                            return Ok((400, false));
                        };
                        if content_length.is_some_and(|prev| prev != value) {
                            return Ok((400, false));
                        }
                        content_length = Some(value);
                    }
                }

                if hosts > 1 || (request.version == Some(1) && hosts != 1) {
                    return Ok((400, false));
                }

                let is_head = request.method == Some("HEAD");
                if matches!(request.method, Some("GET" | "HEAD")) && content_length.unwrap_or(0) > 0
                {
                    return Ok((400, is_head));
                }

                let status = if request.path != Some("/metrics") {
                    404
                } else if !matches!(request.method, Some("GET" | "HEAD")) {
                    405
                } else {
                    200
                };
                return Ok((status, is_head));
            }
            Err(httparse::Error::TooManyHeaders) => return Ok((431, false)),
            Err(_) => return Ok((400, false)),
            Ok(httparse::Status::Partial) => {
                if buffer[..length].windows(4).any(|part| part == b"\r\n\r\n") {
                    return Ok((400, false));
                }
            }
        }

        if length == buffer.len() {
            return Ok((431, false));
        }

        let Some(left) = deadline
            .checked_duration_since(Instant::now())
            .filter(|dur| !dur.is_zero())
        else {
            return Ok((408, false));
        };

        stream.set_read_timeout(Some(left.min(IO_TIMEOUT_SLICE)))?;
        match stream.read(&mut buffer[length..]) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Incomplete Prometheus request",
                ));
            }
            Ok(read_bytes) => length += read_bytes,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                if stop_signal.is_stopped() {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "Prometheus server stopping",
                    ));
                }
                if Instant::now() >= deadline {
                    return Ok((408, false));
                }
            }
            Err(err) => return Err(err),
        }
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        _ => "Service Unavailable",
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use crate::core::error::ErrorCode;
    use crate::modules::monitor::types::{
        CpuTelemetry, FpsProviderKind, FpsSample, FpsSnapshot, FpsState, GpuSource, GpuTelemetry,
        MonitorTelemetryTick, PrometheusStatus, RamTelemetry, SensorProviderKind, SensorStatus,
        TemperatureSource,
    };

    use super::*;

    fn sample_tick() -> MonitorTelemetryTick {
        MonitorTelemetryTick {
            cpu: CpuTelemetry {
                name: "AMD Ryzen 9 7950X".to_string(),
                usage_percent: 25.0,
                frequency_mhz: 4200,
                physical_cores: 16,
                logical_cores: 32,
                per_core_usage: vec![20.0, 30.0],
                temperature_c: Some(64.5),
                temperature_source: TemperatureSource::Hwinfo,
                core_temperatures_c: vec![62.0, 65.0],
                power_watts: Some(52.25),
            },
            ram: RamTelemetry {
                total_bytes: 34_359_738_368.0,
                used_bytes: 17_179_869_184.0,
                available_bytes: 17_179_869_184.0,
                usage_percent: 50.0,
                commit: None,
            },
            gpu: Some(GpuTelemetry {
                name: "NVIDIA GeForce RTX 4080".to_string(),
                source: GpuSource::Nvml,
                asleep: false,
                usage_percent: Some(40.0),
                memory_total_bytes: Some(17_179_869_184.0),
                memory_used_bytes: Some(4_294_967_296.0),
                temperature_c: Some(55.0),
                hotspot_temperature_c: Some(67.5),
                fan_speed_percent: Some(38.0),
                power_watts: Some(120.5),
                core_clock_mhz: Some(2505),
                memory_clock_mhz: Some(11200),
            }),
            sensor_status: SensorStatus::Running {
                provider: SensorProviderKind::Hwinfo,
                detail: "Connected".to_string(),
            },
            uptime_seconds: 1234.0,
            timestamp_ms: 1_765_267_477_500.0,
        }
    }

    fn running_fps_snapshot() -> FpsSnapshot {
        FpsSnapshot {
            enabled: true,
            status: FpsState::Running,
            provider: FpsProviderKind::Rtss,
            presentmon_available: true,
            sample: Some(FpsSample {
                process_name: "game.exe".to_string(),
                process_id: 1234,
                fps: 120.0,
                frame_time_ms: 8.33,
                fps_1_percent_low: Some(96.5),
                fps_01_percent_low: Some(82.0),
                timestamp_ms: 1_765_267_477_500.0,
            }),
        }
    }

    fn exchange(address: SocketAddr, request: &[u8]) -> String {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(request).unwrap();
        let mut response = Vec::new();
        let result = stream.read_to_end(&mut response);
        assert!(
            result.is_ok()
                || (!response.is_empty()
                    && result.unwrap_err().kind() == std::io::ErrorKind::ConnectionReset)
        );
        String::from_utf8(response).unwrap()
    }

    #[test]
    fn rejects_non_loopback_bind_address() {
        let cache = Arc::new(PrometheusCache::new());
        for bad in ["0.0.0.0:0", "192.0.2.1:9464", "not-an-address"] {
            let err = PrometheusServer::start_on(bad, Arc::clone(&cache))
                .err()
                .expect("expected bind validation failure");
            assert_eq!(err.code, ErrorCode::InvalidInput, "address={bad}");
        }
    }

    #[test]
    fn bind_conflict_returns_sanitized_message_and_keeps_os_error_in_detail() {
        let occupied = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral listener");
        let addr = occupied.local_addr().expect("query local addr");
        let cache = Arc::new(PrometheusCache::new());

        let err = PrometheusServer::start_on(&addr.to_string(), cache)
            .err()
            .expect("binding an already-occupied port must fail");

        assert_eq!(err.code, ErrorCode::Unavailable);
        assert!(
            err.message.contains(&addr.port().to_string()),
            "expected port in message, got: {}",
            err.message
        );
        assert!(
            err.message.to_ascii_lowercase().contains("already in use"),
            "expected friendly port-in-use copy, got: {}",
            err.message
        );
        assert!(
            !err.message.contains("os error") && !err.message.contains("10048"),
            "raw OS error leaked into user message: {}",
            err.message
        );
        assert!(
            err.detail.as_deref().is_some_and(|d| !d.is_empty()),
            "expected raw OS diagnostic in detail"
        );

        let perm_msg = format_prometheus_bind_error(
            9464,
            &std::io::Error::new(std::io::ErrorKind::PermissionDenied, "os error 10013"),
        );
        assert!(
            perm_msg.contains("9464")
                && !perm_msg.contains("os error")
                && !perm_msg.contains("10013")
        );

        let listener_msg = format_prometheus_listener_error(9464);
        assert!(listener_msg.contains("9464") && !listener_msg.contains("os error"));
    }

    #[test]
    fn serves_caliber_metrics_on_get_and_empty_body_on_head_and_rejects_bad_requests() {
        let cache = Arc::new(PrometheusCache::new());
        let server = PrometheusServer::start_on("127.0.0.1:0", Arc::clone(&cache)).unwrap();
        let addr = server.local_addr();
        assert!(matches!(
            server.status(),
            PrometheusStatus::Listening { port, .. } if port == addr.port()
        ));

        // Missing snapshot -> 503
        let missing = exchange(addr, b"GET /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(missing.starts_with("HTTP/1.1 503 "), "{missing}");

        // Publish fresh telemetry + running FPS
        cache.update_telemetry(sample_tick(), 1_000);
        cache.update_fps(running_fps_snapshot());

        // GET /metrics -> 200 with caliber_* gauges
        let get_resp = exchange(addr, b"GET /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(get_resp.starts_with("HTTP/1.1 200 OK\r\n"), "{get_resp}");
        assert!(
            get_resp.contains("Content-Type: text/plain; version=0.0.4; charset=utf-8\r\n"),
            "{get_resp}"
        );
        let (get_headers, get_body) = get_resp.split_once("\r\n\r\n").unwrap();
        assert!(
            get_headers.contains(&format!("Content-Length: {}", get_body.len())),
            "{get_headers}"
        );
        assert!(
            get_body.ends_with('\n'),
            "Prometheus exposition format must end with trailing newline"
        );
        let body_lines: Vec<&str> = get_body.lines().collect();
        for (metric_name, expected_value) in [
            ("caliber_cpu_usage_ratio", "0.25"),
            ("caliber_cpu_frequency_hertz", "4200000000"),
            ("caliber_cpu_temperature_celsius", "64.5"),
            ("caliber_cpu_power_watts", "52.25"),
            ("caliber_ram_used_bytes", "17179869184"),
            ("caliber_ram_available_bytes", "17179869184"),
            ("caliber_ram_total_bytes", "34359738368"),
            ("caliber_ram_usage_ratio", "0.5"),
            ("caliber_gpu_usage_ratio", "0.4"),
            ("caliber_gpu_memory_used_bytes", "4294967296"),
            ("caliber_gpu_memory_total_bytes", "17179869184"),
            ("caliber_gpu_temperature_celsius", "55"),
            ("caliber_gpu_hotspot_temperature_celsius", "67.5"),
            ("caliber_gpu_power_watts", "120.5"),
            ("caliber_fps_current", "120"),
            ("caliber_fps_frame_time_ms", "8.33"),
            ("caliber_fps_1_percent_low", "96.5"),
            ("caliber_fps_01_percent_low", "82"),
            ("caliber_snapshot_timestamp_seconds", "1765267477.5"),
        ] {
            let expected_type = format!("# TYPE {metric_name} gauge");
            let expected_sample = format!("{metric_name} {expected_value}");
            let help_prefix = format!("# HELP {metric_name} ");
            assert!(
                body_lines.iter().any(|line| line.starts_with(&help_prefix)),
                "missing HELP line for {metric_name} in:\n{get_body}"
            );
            assert!(
                body_lines.contains(&expected_type.as_str()),
                "missing TYPE line `{expected_type}` in:\n{get_body}"
            );
            assert!(
                body_lines.contains(&expected_sample.as_str()),
                "missing exact metric line `{expected_sample}` in:\n{get_body}"
            );
        }

        // HEAD /metrics -> 200 with Content-Length matching GET body and empty body
        let head_resp = exchange(addr, b"HEAD /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(head_resp.starts_with("HTTP/1.1 200 OK\r\n"), "{head_resp}");
        let (head_headers, head_body) = head_resp.split_once("\r\n\r\n").unwrap();
        assert!(
            head_headers.contains(&format!("Content-Length: {}", get_body.len())),
            "HEAD Content-Length must match GET body len:\n{head_headers}"
        );
        assert!(head_body.is_empty(), "HEAD body must be empty: {head_body}");

        // GET /other -> 404
        let not_found = exchange(addr, b"GET /other HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(not_found.starts_with("HTTP/1.1 404 "), "{not_found}");

        // POST /metrics -> 405 + Allow: GET, HEAD
        let method_not_allowed = exchange(
            addr,
            b"POST /metrics HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(
            method_not_allowed.starts_with("HTTP/1.1 405 "),
            "{method_not_allowed}"
        );
        assert!(
            method_not_allowed.contains("Allow: GET, HEAD\r\n"),
            "{method_not_allowed}"
        );

        // Bad framing / malformed / GET or HEAD with Content-Length > 0 -> 400
        for bad_req in [
            b"INVALID\r\n\r\n".as_slice(),
            b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n",
            b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nContent-Length: abc\r\n\r\n",
            b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nContent-Length: 4\r\n\r\n",
            b"HEAD /metrics HTTP/1.1\r\nHost: localhost\r\nContent-Length: 4\r\n\r\n",
        ] {
            let resp = exchange(addr, bad_req);
            assert!(resp.starts_with("HTTP/1.1 400 "), "{resp}");
        }

        // Stale snapshot (> max(5s, 3 * sample_interval_ms)) -> 503
        cache.update_telemetry_at(
            sample_tick(),
            1_000,
            Instant::now() - Duration::from_secs(6),
        );
        let stale = exchange(addr, b"GET /metrics HTTP/1.1\r\nHost: localhost\r\n\r\n");
        assert!(stale.starts_with("HTTP/1.1 503 "), "{stale}");

        // Stop shuts down cleanly
        server.stop();
        assert_eq!(server.status(), PrometheusStatus::Disabled);
    }

    #[test]
    fn stop_completes_quickly_even_with_idle_client() {
        let cache = Arc::new(PrometheusCache::new());
        let server = PrometheusServer::start_on("127.0.0.1:0", cache).unwrap();
        let addr = server.local_addr();

        let mut idle_client = TcpStream::connect(addr).unwrap();
        idle_client.write_all(b"GET /metrics HTTP/1.1\r\n").unwrap();
        std::thread::sleep(Duration::from_millis(40));

        let started = Instant::now();
        server.stop();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(600),
            "stop() took too long with idle client: {elapsed:?}"
        );
    }

    #[test]
    fn omits_missing_nonfinite_and_inactive_fps_metrics() {
        let mut tick = sample_tick();
        tick.cpu.temperature_c = Some(f32::NAN);
        tick.cpu.power_watts = None;
        tick.gpu = None;

        let body = render_prometheus_metrics(&tick, None);
        assert!(!body.contains("caliber_cpu_temperature_celsius"));
        assert!(!body.contains("caliber_cpu_power_watts"));
        assert!(!body.contains("caliber_gpu_"));
        assert!(!body.contains("caliber_fps_"));
        assert!(body.contains("caliber_cpu_usage_ratio 0.25\n"));

        // Non-running FPS snapshot must not be returned by snapshot_if_fresh
        let cache = PrometheusCache::new();
        let now = Instant::now();
        cache.update_telemetry_at(sample_tick(), 3_000, now);
        cache.update_fps_at(
            FpsSnapshot {
                enabled: true,
                status: FpsState::WaitingForGame,
                provider: FpsProviderKind::Rtss,
                presentmon_available: true,
                sample: running_fps_snapshot().sample,
            },
            now,
        );
        // 3000ms * 3 = 9s staleness window -> 8s is still fresh, 10s is stale
        let (_, fps_opt) = cache
            .snapshot_if_fresh(now + Duration::from_secs(8))
            .expect("8s should be fresh for 3000ms interval (9s max age)");
        assert!(fps_opt.is_none());
        assert!(
            cache
                .snapshot_if_fresh(now + Duration::from_secs(10))
                .is_none()
        );
    }

    #[test]
    fn renders_commit_and_system_cache_gauges_when_present_and_omits_when_none() {
        use crate::modules::monitor::types::CommitMemoryTelemetry;

        let mut tick_with_commit = sample_tick();
        tick_with_commit.ram.commit = Some(CommitMemoryTelemetry {
            used_bytes: 21_474_836_480.0,
            limit_bytes: 42_949_672_960.0,
            peak_bytes: 25_769_803_776.0,
            system_cache_bytes: 4_294_967_296.0,
            usage_percent: 50.0,
        });

        let body_with = render_prometheus_metrics(&tick_with_commit, None);
        for expected in [
            "caliber_memory_commit_used_bytes 21474836480",
            "caliber_memory_commit_limit_bytes 42949672960",
            "caliber_memory_commit_peak_bytes 25769803776",
            "caliber_memory_system_cache_bytes 4294967296",
        ] {
            assert!(
                body_with.contains(expected),
                "missing {expected} in:\n{body_with}"
            );
        }

        let mut tick_without_commit = sample_tick();
        tick_without_commit.ram.commit = None;
        let body_without = render_prometheus_metrics(&tick_without_commit, None);
        assert!(!body_without.contains("caliber_memory_commit_used_bytes"));
        assert!(!body_without.contains("caliber_memory_commit_limit_bytes"));
        assert!(!body_without.contains("caliber_memory_commit_peak_bytes"));
        assert!(!body_without.contains("caliber_memory_system_cache_bytes"));
    }

    #[test]
    fn rejects_oversized_or_malformed_http_headers_and_times_out_slowloris() {
        let cache = Arc::new(PrometheusCache::new());
        cache.update_telemetry(sample_tick(), 1_000);
        let server = PrometheusServer::start_on("127.0.0.1:0", Arc::clone(&cache)).unwrap();
        let addr = server.local_addr();

        // Missing Host on HTTP/1.1 -> 400
        let missing_host = exchange(addr, b"GET /metrics HTTP/1.1\r\n\r\n");
        assert!(missing_host.starts_with("HTTP/1.1 400 "), "{missing_host}");

        // Empty Host -> 400
        let empty_host = exchange(addr, b"GET /metrics HTTP/1.1\r\nHost:\r\n\r\n");
        assert!(empty_host.starts_with("HTTP/1.1 400 "), "{empty_host}");

        // Duplicate Host -> 400
        let dup_host = exchange(
            addr,
            b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nHost: localhost\r\n\r\n",
        );
        assert!(dup_host.starts_with("HTTP/1.1 400 "), "{dup_host}");

        // Conflicting duplicate Content-Length -> 400
        let dup_cl = exchange(
            addr,
            b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nContent-Length: 5\r\n\r\n",
        );
        assert!(dup_cl.starts_with("HTTP/1.1 400 "), "{dup_cl}");

        // > 32 headers -> 431 Request Header Fields Too Large
        let mut too_many_headers = String::from("GET /metrics HTTP/1.1\r\nHost: localhost\r\n");
        for idx in 0..35 {
            let _ = write!(too_many_headers, "X-Caliber-{idx}: ok\r\n");
        }
        too_many_headers.push_str("\r\n");
        let resp_many = exchange(addr, too_many_headers.as_bytes());
        assert!(resp_many.starts_with("HTTP/1.1 431 "), "{resp_many}");

        // > 8 KiB header block -> 431 Request Header Fields Too Large
        let big_value = "a".repeat(MAX_REQUEST_HEADER_BYTES + 128);
        let oversized =
            format!("GET /metrics HTTP/1.1\r\nHost: localhost\r\nX-Pad: {big_value}\r\n\r\n");
        let resp_big = exchange(addr, oversized.as_bytes());
        assert!(resp_big.starts_with("HTTP/1.1 431 "), "{resp_big}");

        // Slowloris (incomplete headers never terminated) -> 408 Request Timeout
        let slowloris = exchange(addr, b"GET /metrics HTTP/1.1\r\nHost: localhost\r\n");
        assert!(slowloris.starts_with("HTTP/1.1 408 "), "{slowloris}");

        server.stop();
    }
}
