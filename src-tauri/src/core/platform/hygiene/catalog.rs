//! Pure curated cache catalog discovery and reparse-safe path filtering.

use std::path::{Path, PathBuf};

use super::{
    CacheCategory, CacheSafetyTier, KnownCacheEnv, KnownCacheSpec, is_reparse_or_symlink_meta,
};

fn is_existing_non_reparse_dir(path: &Path) -> bool {
    let normalized: PathBuf = path.components().collect();
    match std::fs::symlink_metadata(&normalized) {
        Ok(meta) => !is_reparse_or_symlink_meta(&meta) && meta.is_dir(),
        Err(_) => false,
    }
}

fn is_reparse_or_non_dir_if_exists(path: &Path) -> bool {
    let normalized: PathBuf = path.components().collect();
    match std::fs::symlink_metadata(&normalized) {
        Ok(meta) => is_reparse_or_symlink_meta(&meta) || !meta.is_dir(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

fn resolve_non_reparse_dir_chain(base: &Path, segments: &[&str]) -> Option<PathBuf> {
    if !is_existing_non_reparse_dir(base) {
        return None;
    }
    let mut current = base.to_path_buf();
    for seg in segments {
        current.push(seg);
        if !is_existing_non_reparse_dir(&current) {
            return None;
        }
    }
    Some(current)
}

fn allow_cache_subpath(base: &Path, segments: &[&str]) -> Option<PathBuf> {
    if is_reparse_or_non_dir_if_exists(base) {
        return None;
    }
    let mut current = base.to_path_buf();
    let mut missing_seen = false;
    for seg in segments {
        current.push(seg);
        if !missing_seen {
            match std::fs::symlink_metadata(&current) {
                Ok(meta) => {
                    if is_reparse_or_symlink_meta(&meta) || !meta.is_dir() {
                        return None;
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    missing_seen = true;
                }
                Err(_) => return None,
            }
        }
    }
    Some(current)
}

fn slugify_ascii(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    let mut prev_underscore = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !slug.is_empty() {
            slug.push('_');
            prev_underscore = true;
        }
    }
    while slug.ends_with('_') {
        slug.pop();
    }
    slug
}

const IDE_CATALOG: &[(&str, &str)] = &[
    ("Code", "VS Code"),
    ("Code - Insiders", "VS Code Insiders"),
    ("Cursor", "Cursor"),
    ("Windsurf", "Windsurf"),
    ("Antigravity", "Antigravity"),
    ("Antigravity IDE", "Antigravity IDE"),
];

const CHROMIUM_BROWSERS: &[(&str, &str, &[&str])] = &[
    ("chrome", "Chrome", &["Google", "Chrome", "User Data"]),
    (
        "edge",
        "Microsoft Edge",
        &["Microsoft", "Edge", "User Data"],
    ),
    (
        "brave",
        "Brave",
        &["BraveSoftware", "Brave-Browser", "User Data"],
    ),
    ("vivaldi", "Vivaldi", &["Vivaldi", "User Data"]),
];

fn collect_non_reparse_child_dirs(parent: &Path, filter: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse_or_symlink_meta(&meta) || !meta.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if filter(&name) {
            dirs.push((name.to_ascii_lowercase(), path));
        }
    }
    dirs.sort_by(|a, b| a.0.cmp(&b.0));
    dirs.into_iter().map(|(_, path)| path).collect()
}

pub fn build_known_cache_targets_from_env(
    env: &KnownCacheEnv,
    temp_min_age_hours: u32,
) -> Vec<KnownCacheSpec> {
    let mut specs = Vec::new();

    // -------------------------------------------------------------------------
    // Tier 1: Safe (pure temporary files and strictly allowlisted rebuildable caches)
    // -------------------------------------------------------------------------
    if let Some(ref temp) = env.temp_dir {
        specs.push(KnownCacheSpec {
            id: "windows_temp".to_string(),
            name: "Windows User Temp".to_string(),
            description: "Temporary installer and app scratch files for the current user."
                .to_string(),
            impact:
                "Recent files are skipped automatically; active apps recreate needed scratch files."
                    .to_string(),
            tier: CacheSafetyTier::Safe,
            category: CacheCategory::System,
            display_path: temp.clone(),
            roots: vec![temp.clone()],
            min_age_hours: (temp_min_age_hours > 0).then_some(temp_min_age_hours),
        });
    }

    if let Some(ref local) = env.local_appdata
        && let Some(crash_dumps) = allow_cache_subpath(local, &["CrashDumps"])
    {
        specs.push(KnownCacheSpec {
            id: "windows_crash_dumps".to_string(),
            name: "Windows Crash Dumps".to_string(),
            description: "Local crash dump files saved when desktop apps exit unexpectedly."
                .to_string(),
            impact: "Safe to remove unless you are actively debugging a recent crash.".to_string(),
            tier: CacheSafetyTier::Safe,
            category: CacheCategory::System,
            display_path: crash_dumps.clone(),
            roots: vec![crash_dumps],
            min_age_hours: None,
        });
    }

    // IDE caches (strictly VSIX installers and pure cache subdirs; never User/storage dirs)
    if let Some(ref appdata) = env.appdata
        && is_existing_non_reparse_dir(appdata)
    {
        for &(dir_name, label) in IDE_CATALOG {
            let Some(ide_dir) = resolve_non_reparse_dir_chain(appdata, &[dir_name]) else {
                continue;
            };
            let slug = slugify_ascii(dir_name);

            if let Some(vsix_root) = allow_cache_subpath(&ide_dir, &["CachedExtensionVSIXs"]) {
                specs.push(KnownCacheSpec {
                    id: format!("ide_vsix_{slug}"),
                    name: format!("{label} Extension Installers"),
                    description: format!(
                        "Downloaded extension installer packages cached by {label}."
                    ),
                    impact: "Installed extensions, settings, and workspaces stay untouched."
                        .to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Ide,
                    display_path: vsix_root.clone(),
                    roots: vec![vsix_root],
                    min_age_hours: None,
                });
            }

            let cache_roots: Vec<PathBuf> = [
                allow_cache_subpath(&ide_dir, &["CachedData"]),
                allow_cache_subpath(&ide_dir, &["Cache", "Cache_Data"]),
                allow_cache_subpath(&ide_dir, &["Code Cache"]),
                allow_cache_subpath(&ide_dir, &["GPUCache"]),
            ]
            .into_iter()
            .flatten()
            .collect();

            if !cache_roots.is_empty() {
                specs.push(KnownCacheSpec {
                    id: format!("ide_cache_{slug}"),
                    name: format!("{label} App Cache"),
                    description: format!("Pure HTTP, bytecode, and GPU caches created by {label}."),
                    impact: "Settings, extensions, sign-ins, and open workspaces stay untouched."
                        .to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Ide,
                    display_path: ide_dir,
                    roots: cache_roots,
                    min_age_hours: None,
                });
            }
        }
    }

    // Browser pure caches (never Cookies, Network, Login Data, Bookmarks, Local Storage, IndexedDB, Sessions)
    if let Some(ref local) = env.local_appdata
        && is_existing_non_reparse_dir(local)
    {
        for &(slug, label, segments) in CHROMIUM_BROWSERS {
            let Some(user_data) = resolve_non_reparse_dir_chain(local, segments) else {
                continue;
            };

            let profiles = collect_non_reparse_child_dirs(&user_data, |name| {
                name.eq_ignore_ascii_case("default")
                    || name.to_ascii_lowercase().starts_with("profile ")
            });

            let mut roots = Vec::new();
            for profile in profiles {
                for sub in [
                    &["Cache", "Cache_Data"][..],
                    &["Code Cache"][..],
                    &["GPUCache"][..],
                ] {
                    if let Some(path) = allow_cache_subpath(&profile, sub) {
                        roots.push(path);
                    }
                }
            }

            if !roots.is_empty() {
                specs.push(KnownCacheSpec {
                    id: format!("browser_{slug}"),
                    name: format!("{label} Web Cache"),
                    description: format!(
                        "Cached web assets, compiled scripts, and GPU shaders across {label} profiles."
                    ),
                    impact: "Sign-ins, cookies, bookmarks, history, and open tabs stay untouched."
                        .to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Browser,
                    display_path: user_data,
                    roots,
                    min_age_hours: None,
                });
            }
        }

        if let Some(ff_profiles) =
            resolve_non_reparse_dir_chain(local, &["Mozilla", "Firefox", "Profiles"])
        {
            let profiles = collect_non_reparse_child_dirs(&ff_profiles, |_| true);
            let roots: Vec<PathBuf> = profiles
                .iter()
                .filter_map(|profile| allow_cache_subpath(profile, &["cache2"]))
                .collect();

            if !roots.is_empty() {
                specs.push(KnownCacheSpec {
                    id: "browser_firefox".to_string(),
                    name: "Firefox Web Cache".to_string(),
                    description: "Cached web assets stored across Firefox profiles.".to_string(),
                    impact: "Sign-ins, cookies, bookmarks, history, and open tabs stay untouched."
                        .to_string(),
                    tier: CacheSafetyTier::Safe,
                    category: CacheCategory::Browser,
                    display_path: ff_profiles,
                    roots,
                    min_age_hours: None,
                });
            }
        }
    }

    // Discord pure caches
    if let Some(ref appdata) = env.appdata
        && let Some(discord_dir) = resolve_non_reparse_dir_chain(appdata, &["discord"])
    {
        let roots: Vec<PathBuf> = [
            allow_cache_subpath(&discord_dir, &["Cache", "Cache_Data"]),
            allow_cache_subpath(&discord_dir, &["Code Cache"]),
            allow_cache_subpath(&discord_dir, &["GPUCache"]),
        ]
        .into_iter()
        .flatten()
        .collect();

        if !roots.is_empty() {
            specs.push(KnownCacheSpec {
                id: "discord_cache".to_string(),
                name: "Discord App Cache".to_string(),
                description: "Cached media previews, scripts, and GPU shaders used by Discord."
                    .to_string(),
                impact: "Your login session, servers, and preferences stay untouched.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::System,
                display_path: discord_dir,
                roots,
                min_age_hours: None,
            });
        }
    }

    // Tier 1 Developer download/build caches (NOTE: global pnpm store is NEVER included here)
    if let Some(ref local) = env.local_appdata {
        let npm_local = allow_cache_subpath(local, &["npm-cache"]);
        let npm_roaming = env
            .appdata
            .as_deref()
            .and_then(|a| allow_cache_subpath(a, &["npm-cache"]));
        let npm_path = if npm_local
            .as_deref()
            .is_some_and(is_existing_non_reparse_dir)
        {
            npm_local
        } else if npm_roaming
            .as_deref()
            .is_some_and(is_existing_non_reparse_dir)
        {
            npm_roaming
        } else {
            npm_local
        };

        if let Some(npm_root) = npm_path {
            specs.push(KnownCacheSpec {
                id: "npm_cache".to_string(),
                name: "npm Cache".to_string(),
                description: "Downloaded npm package archives and registry metadata.".to_string(),
                impact: "Packages re-download automatically on your next install.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: npm_root.clone(),
                roots: vec![npm_root],
                min_age_hours: None,
            });
        }

        if let Some(pip_root) = allow_cache_subpath(local, &["pip", "Cache"]) {
            specs.push(KnownCacheSpec {
                id: "pip_cache".to_string(),
                name: "pip Wheel & HTTP Cache".to_string(),
                description: "Cached Python wheels and HTTP responses saved by pip.".to_string(),
                impact: "Wheels re-download automatically on your next pip install.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: pip_root.clone(),
                roots: vec![pip_root],
                min_age_hours: None,
            });
        }

        if let Some(nuget_http) = allow_cache_subpath(local, &["NuGet", "v3-cache"]) {
            specs.push(KnownCacheSpec {
                id: "nuget_cache".to_string(),
                name: "NuGet HTTP Cache".to_string(),
                description: "Cached .NET NuGet v3 index and package download responses."
                    .to_string(),
                impact: "Refreshes automatically on the next dotnet or NuGet restore.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: nuget_http.clone(),
                roots: vec![nuget_http],
                min_age_hours: None,
            });
        }

        if let Some(uv_root) = allow_cache_subpath(local, &["uv", "cache"]) {
            specs.push(KnownCacheSpec {
                id: "uv_cache".to_string(),
                name: "uv Package Cache".to_string(),
                description: "Cached Python wheels and metadata stored by uv.".to_string(),
                impact: "Rebuilds automatically the next time uv installs packages.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: uv_root.clone(),
                roots: vec![uv_root],
                min_age_hours: None,
            });
        }

        if let Some(yarn_root) = allow_cache_subpath(local, &["Yarn", "Cache"]) {
            specs.push(KnownCacheSpec {
                id: "yarn_cache".to_string(),
                name: "Yarn Cache".to_string(),
                description: "Downloaded JavaScript package archives cached by Yarn.".to_string(),
                impact: "Packages re-download automatically on your next yarn install.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: yarn_root.clone(),
                roots: vec![yarn_root],
                min_age_hours: None,
            });
        }

        if let Some(go_root) = allow_cache_subpath(local, &["go-build"]) {
            specs.push(KnownCacheSpec {
                id: "go_build_cache".to_string(),
                name: "Go Build Cache".to_string(),
                description: "Compiled Go package objects cached across local builds.".to_string(),
                impact: "Next Go build recompiles needed packages cleanly.".to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: go_root.clone(),
                roots: vec![go_root],
                min_age_hours: None,
            });
        }

        if let Some(sccache_root) = allow_cache_subpath(local, &["Mozilla", "sccache"]) {
            specs.push(KnownCacheSpec {
                id: "sccache".to_string(),
                name: "sccache Compilation Cache".to_string(),
                description: "Cached Rust and C/C++ object files stored by sccache.".to_string(),
                impact: "Next build recompiles cold artifacts and repopulates the cache."
                    .to_string(),
                tier: CacheSafetyTier::Safe,
                category: CacheCategory::Developer,
                display_path: sccache_root.clone(),
                roots: vec![sccache_root],
                min_age_hours: None,
            });
        }
    }

    if let Some(ref profile) = env.user_profile
        && let Some(bun_root) = allow_cache_subpath(profile, &[".bun", "install", "cache"])
    {
        specs.push(KnownCacheSpec {
            id: "bun_cache".to_string(),
            name: "Bun Install Cache".to_string(),
            description: "Downloaded JavaScript packages cached by Bun.".to_string(),
            impact: "Packages re-download automatically on your next bun install.".to_string(),
            tier: CacheSafetyTier::Safe,
            category: CacheCategory::Developer,
            display_path: bun_root.clone(),
            roots: vec![bun_root],
            min_age_hours: None,
        });
    }

    // -------------------------------------------------------------------------
    // Tier 2: Review (re-downloadable or rebuildable, with noticeable warm-up cost)
    // -------------------------------------------------------------------------
    if let Some(ref local) = env.local_appdata {
        if let Some(d3d_root) = allow_cache_subpath(local, &["D3DSCache"]) {
            specs.push(KnownCacheSpec {
                id: "directx_shaders".to_string(),
                name: "DirectX Shader Cache".to_string(),
                description: "Compiled DirectX shaders stored for games and 3D apps.".to_string(),
                impact: "Games may stutter briefly while shaders recompile on next launch."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::System,
                display_path: d3d_root.clone(),
                roots: vec![d3d_root],
                min_age_hours: None,
            });
        }

        let nvidia_roots: Vec<PathBuf> = [
            resolve_non_reparse_dir_chain(local, &["NVIDIA", "DXCache"]),
            resolve_non_reparse_dir_chain(local, &["NVIDIA", "GLCache"]),
            resolve_non_reparse_dir_chain(local, &["NVIDIA Corporation", "NV_Cache"]),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(first) = nvidia_roots.first().cloned() {
            specs.push(KnownCacheSpec {
                id: "nvidia_shaders".to_string(),
                name: "NVIDIA Shader Cache".to_string(),
                description: "Compiled GPU shaders cached by the NVIDIA graphics driver."
                    .to_string(),
                impact: "Games may stutter briefly while shaders recompile on next launch."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::System,
                display_path: first,
                roots: nvidia_roots,
                min_age_hours: None,
            });
        }

        let amd_roots: Vec<PathBuf> = [
            resolve_non_reparse_dir_chain(local, &["AMD", "DxCache"]),
            resolve_non_reparse_dir_chain(local, &["AMD", "GLCache"]),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(first) = amd_roots.first().cloned() {
            specs.push(KnownCacheSpec {
                id: "amd_shaders".to_string(),
                name: "AMD Shader Cache".to_string(),
                description: "Compiled GPU shaders cached by the AMD graphics driver.".to_string(),
                impact: "Games may stutter briefly while shaders recompile on next launch."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::System,
                display_path: first,
                roots: amd_roots,
                min_age_hours: None,
            });
        }

        if let Some(intel_root) = resolve_non_reparse_dir_chain(local, &["Intel", "ShaderCache"]) {
            specs.push(KnownCacheSpec {
                id: "intel_shaders".to_string(),
                name: "Intel Shader Cache".to_string(),
                description: "Compiled GPU shaders cached by the Intel graphics driver."
                    .to_string(),
                impact: "Games and apps may take slightly longer to warm up on next launch."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::System,
                display_path: intel_root.clone(),
                roots: vec![intel_root],
                min_age_hours: None,
            });
        }
    }

    let cargo_home = env
        .cargo_home
        .clone()
        .or_else(|| env.user_profile.as_ref().map(|p| p.join(".cargo")));
    if let Some(ref cargo) = cargo_home {
        if let Some(cargo_cache_root) = allow_cache_subpath(cargo, &["registry", "cache"]) {
            specs.push(KnownCacheSpec {
                id: "cargo_cache".to_string(),
                name: "Cargo Registry Cache".to_string(),
                description: "Downloaded Rust crate archives cached by Cargo.".to_string(),
                impact: "Crates re-download from crates.io when next needed.".to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path: cargo_cache_root.clone(),
                roots: vec![cargo_cache_root],
                min_age_hours: None,
            });
        }

        let cargo_src_roots: Vec<PathBuf> = [
            allow_cache_subpath(cargo, &["registry", "src"]),
            allow_cache_subpath(cargo, &["git", "checkouts"]),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !cargo_src_roots.is_empty() {
            let display_path = cargo_src_roots
                .iter()
                .find(|p| is_existing_non_reparse_dir(p))
                .cloned()
                .unwrap_or_else(|| cargo_src_roots[0].clone());
            specs.push(KnownCacheSpec {
                id: "cargo_src".to_string(),
                name: "Cargo Unpacked Sources".to_string(),
                description: "Unpacked Rust registry sources and Git dependency checkouts."
                    .to_string(),
                impact: "Cargo re-extracts or re-fetches sources on the next build.".to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path,
                roots: cargo_src_roots,
                min_age_hours: None,
            });
        }
    }

    if let Some(ref profile) = env.user_profile
        && let Some(nuget_pkgs) = allow_cache_subpath(profile, &[".nuget", "packages"])
    {
        specs.push(KnownCacheSpec {
            id: "nuget_packages".to_string(),
            name: "NuGet Global Packages".to_string(),
            description: "Extracted .NET packages shared across local solutions.".to_string(),
            impact: "Solutions will re-download required packages on the next dotnet restore."
                .to_string(),
            tier: CacheSafetyTier::Review,
            category: CacheCategory::Developer,
            display_path: nuget_pkgs.clone(),
            roots: vec![nuget_pkgs],
            min_age_hours: None,
        });
    }

    if let Some(ref local) = env.local_appdata
        && let Some(pw_root) = allow_cache_subpath(local, &["ms-playwright"])
    {
        specs.push(KnownCacheSpec {
            id: "playwright_browsers".to_string(),
            name: "Playwright Browsers".to_string(),
            description: "Downloaded browser binaries used by Playwright test suites.".to_string(),
            impact: "Requires running playwright install again before end-to-end tests."
                .to_string(),
            tier: CacheSafetyTier::Review,
            category: CacheCategory::Developer,
            display_path: pw_root.clone(),
            roots: vec![pw_root],
            min_age_hours: None,
        });
    }

    if let Some(ref profile) = env.user_profile {
        if let Some(gradle_root) = allow_cache_subpath(profile, &[".gradle", "caches"]) {
            specs.push(KnownCacheSpec {
                id: "gradle_caches".to_string(),
                name: "Gradle Caches".to_string(),
                description: "Downloaded dependencies and build caches stored by Gradle."
                    .to_string(),
                impact: "Gradle re-downloads dependencies on the next build.".to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path: gradle_root.clone(),
                roots: vec![gradle_root],
                min_age_hours: None,
            });
        }

        if let Some(maven_root) = allow_cache_subpath(profile, &[".m2", "repository"]) {
            specs.push(KnownCacheSpec {
                id: "maven_repository".to_string(),
                name: "Maven Local Repository".to_string(),
                description: "Downloaded JAR artifacts cached locally by Apache Maven.".to_string(),
                impact: "Maven re-downloads project dependencies on the next build.".to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path: maven_root.clone(),
                roots: vec![maven_root],
                min_age_hours: None,
            });
        }

        let ai_roots: Vec<PathBuf> = [
            resolve_non_reparse_dir_chain(profile, &[".cache", "huggingface"]),
            resolve_non_reparse_dir_chain(profile, &[".cache", "torch"]),
        ]
        .into_iter()
        .flatten()
        .collect();
        if let Some(first) = ai_roots.first().cloned() {
            specs.push(KnownCacheSpec {
                id: "ai_model_caches".to_string(),
                name: "AI Model Caches".to_string(),
                description: "Downloaded model weights cached by Hugging Face and PyTorch."
                    .to_string(),
                impact: "Large models will need to be downloaded again before next local use."
                    .to_string(),
                tier: CacheSafetyTier::Review,
                category: CacheCategory::Developer,
                display_path: first,
                roots: ai_roots,
                min_age_hours: None,
            });
        }
    }

    specs
}

pub fn default_known_cache_targets(temp_min_age_hours: u32) -> Vec<KnownCacheSpec> {
    build_known_cache_targets_from_env(&KnownCacheEnv::from_process_env(), temp_min_age_hours)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curated_catalog_omits_global_pnpm_store_and_sets_temp_age_guard() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let temp = dir.path().join("Temp");
        let local = dir.path().join("LocalAppData");
        let appdata = dir.path().join("AppData");
        let profile = dir.path().join("UserProfile");
        fs::create_dir_all(&temp).unwrap();
        fs::create_dir_all(local.join("pnpm").join("store")).unwrap();
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(&profile).unwrap();

        let env = KnownCacheEnv {
            temp_dir: Some(temp.clone()),
            local_appdata: Some(local.clone()),
            appdata: Some(appdata),
            user_profile: Some(profile),
            cargo_home: None,
        };

        let specs = build_known_cache_targets_from_env(&env, 24);
        assert!(
            specs.iter().all(|s| s.id != "pnpm_store"),
            "global pnpm store must NEVER appear in curated auto-clean catalog"
        );
        assert!(
            specs.iter().all(|s| {
                !s.roots.iter().any(|r| {
                    r.to_string_lossy()
                        .to_ascii_lowercase()
                        .contains("pnpm\\store")
                })
            }),
            "no curated cache root may point at global pnpm store"
        );

        let win_temp = specs
            .iter()
            .find(|s| s.id == "windows_temp")
            .expect("windows_temp must be emitted");
        assert_eq!(win_temp.tier, CacheSafetyTier::Safe);
        assert_eq!(win_temp.category, CacheCategory::System);
        assert_eq!(win_temp.display_path, temp);
        assert_eq!(win_temp.roots, vec![temp.clone()]);
        assert_eq!(win_temp.min_age_hours, Some(24));

        // When temp_min_age_hours == 0, min_age_hours must be None
        let specs_zero = build_known_cache_targets_from_env(&env, 0);
        let win_temp_zero = specs_zero
            .iter()
            .find(|s| s.id == "windows_temp")
            .expect("windows_temp must be emitted when age guard is 0");
        assert_eq!(win_temp_zero.min_age_hours, None);

        // Tier 1 safe developer and system targets should be present
        for expected_id in [
            "windows_crash_dumps",
            "npm_cache",
            "pip_cache",
            "nuget_cache",
            "uv_cache",
            "yarn_cache",
            "bun_cache",
            "go_build_cache",
            "sccache",
        ] {
            let spec = specs
                .iter()
                .find(|s| s.id == expected_id)
                .unwrap_or_else(|| panic!("expected safe target '{expected_id}'"));
            assert_eq!(spec.tier, CacheSafetyTier::Safe);
        }
    }

    #[test]
    fn curated_catalog_discovers_ide_and_browser_pure_caches_without_touching_session_dirs() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let local = dir.path().join("LocalAppData");
        let appdata = dir.path().join("AppData");
        let profile = dir.path().join("UserProfile");

        // IDE dirs: Code - Insiders and Antigravity IDE
        let code_insiders = appdata.join("Code - Insiders");
        fs::create_dir_all(code_insiders.join("CachedExtensionVSIXs")).unwrap();
        fs::create_dir_all(code_insiders.join("Cache").join("Cache_Data")).unwrap();
        fs::create_dir_all(code_insiders.join("User").join("globalStorage")).unwrap();
        fs::create_dir_all(code_insiders.join("Local Storage")).unwrap();

        let antigravity_ide = appdata.join("Antigravity IDE");
        fs::create_dir_all(antigravity_ide.join("CachedData")).unwrap();

        // Chrome with Default and Profile 2 + sensitive session dirs
        let chrome_ud = local.join("Google").join("Chrome").join("User Data");
        fs::create_dir_all(chrome_ud.join("Default").join("Cache").join("Cache_Data")).unwrap();
        fs::create_dir_all(chrome_ud.join("Default").join("Network")).unwrap();
        fs::create_dir_all(chrome_ud.join("Default").join("Local Storage")).unwrap();
        fs::create_dir_all(chrome_ud.join("Profile 2").join("GPUCache")).unwrap();
        fs::create_dir_all(chrome_ud.join("System Profile").join("GPUCache")).unwrap();

        // Firefox profile
        let ff_profiles = local.join("Mozilla").join("Firefox").join("Profiles");
        fs::create_dir_all(ff_profiles.join("abc123.default-release").join("cache2")).unwrap();

        // Discord
        let discord = appdata.join("discord");
        fs::create_dir_all(discord.join("Cache").join("Cache_Data")).unwrap();
        fs::create_dir_all(discord.join("Local Storage")).unwrap();

        let env = KnownCacheEnv {
            temp_dir: None,
            local_appdata: Some(local),
            appdata: Some(appdata),
            user_profile: Some(profile),
            cargo_home: None,
        };

        let specs = build_known_cache_targets_from_env(&env, 24);

        let vsix = specs
            .iter()
            .find(|s| s.id == "ide_vsix_code_insiders")
            .expect("ide_vsix_code_insiders must be emitted");
        assert_eq!(vsix.tier, CacheSafetyTier::Safe);
        assert_eq!(vsix.category, CacheCategory::Ide);
        assert_eq!(
            vsix.display_path,
            code_insiders.join("CachedExtensionVSIXs")
        );
        assert_eq!(vsix.roots, vec![code_insiders.join("CachedExtensionVSIXs")]);

        let ide_cache = specs
            .iter()
            .find(|s| s.id == "ide_cache_code_insiders")
            .expect("ide_cache_code_insiders must be emitted");
        assert_eq!(ide_cache.tier, CacheSafetyTier::Safe);
        assert_eq!(ide_cache.category, CacheCategory::Ide);
        assert_eq!(ide_cache.display_path, code_insiders);
        assert!(ide_cache.roots.contains(&code_insiders.join("CachedData")));
        assert!(
            ide_cache
                .roots
                .contains(&code_insiders.join("Cache").join("Cache_Data"))
        );
        assert!(ide_cache.roots.contains(&code_insiders.join("Code Cache")));
        assert!(ide_cache.roots.contains(&code_insiders.join("GPUCache")));
        assert_eq!(ide_cache.roots.len(), 4);

        assert!(
            specs.iter().any(|s| s.id == "ide_vsix_antigravity_ide"),
            "slug for 'Antigravity IDE' must be antigravity_ide"
        );
        assert!(specs.iter().any(|s| s.id == "ide_cache_antigravity_ide"));

        let chrome = specs
            .iter()
            .find(|s| s.id == "browser_chrome")
            .expect("browser_chrome must be emitted");
        assert_eq!(chrome.tier, CacheSafetyTier::Safe);
        assert_eq!(chrome.category, CacheCategory::Browser);
        assert_eq!(chrome.display_path, chrome_ud);
        assert!(
            chrome
                .roots
                .contains(&chrome_ud.join("Default").join("Cache").join("Cache_Data"))
        );
        assert!(
            chrome
                .roots
                .contains(&chrome_ud.join("Profile 2").join("GPUCache"))
        );
        assert!(
            chrome
                .roots
                .iter()
                .all(|r| !r.to_string_lossy().contains("System Profile")),
            "System Profile must not be matched as Default or Profile *"
        );

        let firefox = specs
            .iter()
            .find(|s| s.id == "browser_firefox")
            .expect("browser_firefox must be emitted");
        assert_eq!(firefox.tier, CacheSafetyTier::Safe);
        assert_eq!(firefox.category, CacheCategory::Browser);
        assert_eq!(firefox.display_path, ff_profiles);
        assert_eq!(
            firefox.roots,
            vec![ff_profiles.join("abc123.default-release").join("cache2")]
        );

        let discord_spec = specs
            .iter()
            .find(|s| s.id == "discord_cache")
            .expect("discord_cache must be emitted");
        assert_eq!(discord_spec.tier, CacheSafetyTier::Safe);
        assert_eq!(discord_spec.category, CacheCategory::System);
        assert_eq!(discord_spec.display_path, discord);
        assert_eq!(discord_spec.roots.len(), 3);

        // No sensitive session/profile directories may appear in ANY emitted root
        for forbidden in [
            "user",
            "globalstorage",
            "workspacestorage",
            "local storage",
            "cookies",
            "network",
            "login data",
            "bookmarks",
            "indexeddb",
            "sessions",
        ] {
            for spec in &specs {
                for root in &spec.roots {
                    let lower = root.to_string_lossy().to_ascii_lowercase();
                    assert!(
                        !lower.ends_with(forbidden) && !lower.contains(&format!("\\{forbidden}\\")),
                        "sensitive dir '{forbidden}' leaked into root '{}' of '{}'",
                        root.display(),
                        spec.id
                    );
                }
            }
        }
    }

    #[test]
    fn curated_catalog_classifies_shaders_cargo_nuget_packages_playwright_and_ai_as_review() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let local = dir.path().join("LocalAppData");
        let profile = dir.path().join("UserProfile");
        let cargo = dir.path().join("CargoHome");

        fs::create_dir_all(local.join("NVIDIA").join("DXCache")).unwrap();
        fs::create_dir_all(local.join("NVIDIA Corporation").join("NV_Cache")).unwrap();
        fs::create_dir_all(local.join("AMD").join("GLCache")).unwrap();
        fs::create_dir_all(local.join("Intel").join("ShaderCache")).unwrap();
        fs::create_dir_all(profile.join(".cache").join("huggingface")).unwrap();
        fs::create_dir_all(cargo.join("git").join("checkouts")).unwrap();

        let env = KnownCacheEnv {
            temp_dir: None,
            local_appdata: Some(local.clone()),
            appdata: None,
            user_profile: Some(profile.clone()),
            cargo_home: Some(cargo.clone()),
        };

        let specs = build_known_cache_targets_from_env(&env, 24);

        for (id, expected_cat) in [
            ("directx_shaders", CacheCategory::System),
            ("nvidia_shaders", CacheCategory::System),
            ("amd_shaders", CacheCategory::System),
            ("intel_shaders", CacheCategory::System),
            ("cargo_cache", CacheCategory::Developer),
            ("cargo_src", CacheCategory::Developer),
            ("nuget_packages", CacheCategory::Developer),
            ("playwright_browsers", CacheCategory::Developer),
            ("gradle_caches", CacheCategory::Developer),
            ("maven_repository", CacheCategory::Developer),
            ("ai_model_caches", CacheCategory::Developer),
        ] {
            let spec = specs
                .iter()
                .find(|s| s.id == id)
                .unwrap_or_else(|| panic!("expected review target '{id}'"));
            assert_eq!(
                spec.tier,
                CacheSafetyTier::Review,
                "target '{id}' must be Review"
            );
            assert_eq!(
                spec.category, expected_cat,
                "target '{id}' category mismatch"
            );
        }

        let nvidia = specs.iter().find(|s| s.id == "nvidia_shaders").unwrap();
        assert_eq!(
            nvidia.roots,
            vec![
                local.join("NVIDIA").join("DXCache"),
                local.join("NVIDIA Corporation").join("NV_Cache"),
            ]
        );
        assert_eq!(nvidia.display_path, local.join("NVIDIA").join("DXCache"));

        let cargo_src = specs.iter().find(|s| s.id == "cargo_src").unwrap();
        assert_eq!(cargo_src.display_path, cargo.join("git").join("checkouts"));

        let ai = specs.iter().find(|s| s.id == "ai_model_caches").unwrap();
        assert_eq!(ai.roots, vec![profile.join(".cache").join("huggingface")]);
        assert_eq!(ai.display_path, profile.join(".cache").join("huggingface"));
    }

    #[cfg(windows)]
    #[test]
    fn curated_catalog_skips_reparse_parent_ide_and_browser_profile_dirs() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let local = dir.path().join("LocalAppData");
        let appdata = dir.path().join("AppData");
        let outside = dir.path().join("OutsideTarget");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(&appdata).unwrap();
        fs::create_dir_all(outside.join("Cache").join("Cache_Data")).unwrap();
        fs::create_dir_all(outside.join("Default").join("GPUCache")).unwrap();
        fs::create_dir_all(outside.join("cache2")).unwrap();

        let make_junction = |link: &Path, target: &Path| {
            let status = std::process::Command::new("cmd")
                .args([
                    "/C",
                    "mklink",
                    "/J",
                    &link.to_string_lossy(),
                    &target.to_string_lossy(),
                ])
                .status()
                .unwrap();
            assert!(status.success(), "mklink /J should succeed");
        };

        // 1. IDE dir `Code` is itself a junction -> must be skipped completely
        let code_junction = appdata.join("Code");
        make_junction(&code_junction, &outside);

        // 2. IDE dir `Cursor` is real, but its `Cache` intermediate dir is a junction ->
        //    `Cache\Cache_Data` must be omitted while other safe subdirs remain.
        let cursor_dir = appdata.join("Cursor");
        fs::create_dir_all(&cursor_dir).unwrap();
        let cursor_cache_junction = cursor_dir.join("Cache");
        make_junction(&cursor_cache_junction, &outside);

        // 3. Chrome `User Data` is real with a real `Default` profile and a junction `Profile 1`
        let chrome_ud = local.join("Google").join("Chrome").join("User Data");
        fs::create_dir_all(chrome_ud.join("Default").join("GPUCache")).unwrap();
        let chrome_profile_junction = chrome_ud.join("Profile 1");
        make_junction(&chrome_profile_junction, &outside);

        // 4. Edge `User Data` itself is a junction -> `browser_edge` must be skipped
        let edge_parent = local.join("Microsoft").join("Edge");
        fs::create_dir_all(&edge_parent).unwrap();
        let edge_ud_junction = edge_parent.join("User Data");
        make_junction(&edge_ud_junction, &outside);

        // 5. Firefox `Profiles` contains a junction profile -> must be skipped
        let ff_profiles = local.join("Mozilla").join("Firefox").join("Profiles");
        fs::create_dir_all(&ff_profiles).unwrap();
        let ff_profile_junction = ff_profiles.join("linked.default");
        make_junction(&ff_profile_junction, &outside);

        // 6. NVIDIA parent dir is a junction -> `nvidia_shaders` must be skipped
        let nvidia_junction = local.join("NVIDIA");
        make_junction(&nvidia_junction, &outside);
        fs::create_dir_all(outside.join("DXCache")).unwrap();

        let env = KnownCacheEnv {
            temp_dir: None,
            local_appdata: Some(local),
            appdata: Some(appdata),
            user_profile: None,
            cargo_home: None,
        };

        let specs = build_known_cache_targets_from_env(&env, 24);

        assert!(
            specs.iter().all(|s| !s.id.ends_with("_code")),
            "junction IDE dir 'Code' must not produce any targets"
        );

        let cursor_cache = specs
            .iter()
            .find(|s| s.id == "ide_cache_cursor")
            .expect("real Cursor dir should still emit ide_cache_cursor");
        assert!(
            cursor_cache
                .roots
                .iter()
                .all(|r| !r.to_string_lossy().contains("Cache_Data")),
            "junction intermediate 'Cache' must exclude Cache\\Cache_Data"
        );

        let chrome = specs
            .iter()
            .find(|s| s.id == "browser_chrome")
            .expect("Chrome with real Default profile must still be emitted");
        assert!(
            chrome
                .roots
                .iter()
                .all(|r| !r.to_string_lossy().contains("Profile 1")),
            "junction browser profile 'Profile 1' must be skipped"
        );
        assert!(
            chrome
                .roots
                .iter()
                .any(|r| r.to_string_lossy().contains("Default"))
        );

        assert!(
            specs.iter().all(|s| s.id != "browser_edge"),
            "junction Edge User Data dir must be skipped"
        );
        assert!(
            specs.iter().all(|s| s.id != "browser_firefox"),
            "Firefox Profiles containing only a junction profile must be skipped"
        );
        assert!(
            specs.iter().all(|s| s.id != "nvidia_shaders"),
            "junction NVIDIA parent dir must be skipped"
        );

        // Clean up junctions before TempDir drops
        let _ = fs::remove_dir(&nvidia_junction);
        let _ = fs::remove_dir(&ff_profile_junction);
        let _ = fs::remove_dir(&edge_ud_junction);
        let _ = fs::remove_dir(&chrome_profile_junction);
        let _ = fs::remove_dir(&cursor_cache_junction);
        let _ = fs::remove_dir(&code_junction);
    }
}
