import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type {
  CacheScanReport,
  FolderListing,
  HygieneScanProgressEvent,
  SpaceRadarItem,
} from "@/shared/ipc";

const mockCommands = vi.hoisted(() => ({
  analyzeHygieneFolder: vi.fn(),
  listHygieneFolder: vi.fn(),
  closeHygieneFolderAnalysis: vi.fn(),
  cancelHygieneScan: vi.fn(),
  pickHygieneSpaceFolder: vi.fn(),
}));

const mockEvents = vi.hoisted(() => ({
  hygieneScanProgressEvent: { listen: vi.fn() },
}));

vi.mock("@/shared/ipc", () => ({ commands: mockCommands, events: mockEvents }));

import { SpaceTab } from "./SpaceTab";
import { StorageOverviewStrip } from "./StorageOverviewStrip";

const GB = 1024 ** 3;

const radarFolder: SpaceRadarItem = {
  id: "radar:jetbrains",
  name: "JetBrains",
  path: "C:\\Local\\JetBrains",
  isFolder: true,
  bytes: 6 * GB,
  fileCount: 900,
  kind: "app_data",
  reason: "Large application data folder under Local AppData.",
  recommendedCommand: null,
  daysSinceModified: 4,
  truncated: false,
  earlier: null,
};

const radarFile: SpaceRadarItem = {
  ...radarFolder,
  id: "radar:setup",
  name: "setup.exe",
  path: "C:\\Downloads\\setup.exe",
  isFolder: false,
  bytes: GB,
  kind: "large_installer",
};

const rootListing: FolderListing = {
  analysisId: "id",
  folder: 0,
  path: "C:\\Local\\JetBrains",
  crumbs: [{ folder: 0, name: "JetBrains" }],
  bytes: 8 * GB,
  fileCount: 1200,
  folderCount: 40,
  folders: [
    {
      folder: 1,
      name: "IntelliJ",
      path: "C:\\Local\\JetBrains\\IntelliJ",
      bytes: 5 * GB,
      fileCount: 1000,
      daysSinceModified: 0,
    },
    {
      folder: 2,
      name: "logs",
      path: "C:\\Local\\JetBrains\\logs",
      bytes: 0.02 * GB,
      fileCount: 1,
      daysSinceModified: null,
    },
  ],
  unlistedFolderCount: 0,
  unlistedFolderBytes: 0,
  files: [
    {
      name: "index.db",
      path: "C:\\Local\\JetBrains\\index.db",
      bytes: 2 * GB,
      daysSinceModified: 3,
    },
  ],
  directFileCount: 4,
  directBytes: 2.5 * GB,
  hasUnindexedFolders: false,
  unreadableFolderCount: 0,
  skippedLinkCount: 0,
  capped: false,
};

const childListing: FolderListing = {
  ...rootListing,
  folder: 1,
  path: "C:\\Local\\JetBrains\\IntelliJ",
  crumbs: [
    { folder: 0, name: "JetBrains" },
    { folder: 1, name: "IntelliJ" },
  ],
  bytes: 5 * GB,
  folders: [],
  files: [],
  directFileCount: 0,
  directBytes: 0,
};

const ok = <T,>(data: T) => ({ status: "ok" as const, data });

const onRevealPath = vi.fn();

function renderSpaceTab(
  scanning = false,
  overrides: Partial<CacheScanReport> = {},
) {
  return render(
    <SpaceTab
      config={{
        projectScanRoots: [],
        staleDays: 30,
        tempMinAgeHours: 24,
        radarThresholdMb: 500,
        radarExtraRoots: [],
      }}
      scan={{
        report: {
          storageOverview: null,
          targets: [],
          projectArtifacts: [],
          spaceRadar: [radarFolder, radarFile],
          spaceCoverage: null,
          totalReclaimableBytes: 0,
          totalSafeBytes: 0,
          totalReviewBytes: 0,
          totalActiveArtifactBytes: 0,
          scannedAt: "2026-12-31T08:00:00Z",
          warnings: [],
          incomplete: false,
          finishedLocations: 1,
          totalLocations: 1,
          ...overrides,
        },
        live: scanning,
        scanning,
        progress: null,
        cancelling: false,
      }}
      storageOverview={null}
      loadingOverview={false}
      overviewError={null}
      savingConfig={false}
      onScan={vi.fn()}
      onCancelScan={vi.fn()}
      onRefreshOverview={vi.fn()}
      onOpenRecycleBin={vi.fn()}
      onRevealPath={onRevealPath}
      onSaveConfig={vi.fn()}
    />,
  );
}

const button = (name: string | RegExp) => screen.getByRole("button", { name });
/** Clicks like a user, who also moves the focus to the button. */
const press = async (name: string) => {
  await act(async () => {
    button(name).focus();
    fireEvent.click(button(name));
  });
};
const lookInside = () => press("Look inside JetBrains");
const analysisId = () =>
  mockCommands.analyzeHygieneFolder.mock.lastCall?.[0] as string;
const pressBackspace = async () => {
  await act(async () => {
    fireEvent.keyDown(document.activeElement ?? document.body, {
      key: "Backspace",
    });
  });
};

describe("SpaceTab results", () => {
  const earlier = (bytes: number | null) => ({
    scannedAt: "2025-12-12T08:00:00Z",
    bytes,
  });
  const rowNames = () =>
    within(screen.getByRole("region", { name: "Space Radar" }))
      .getAllByRole("listitem")
      .map((row) => row.textContent?.match(/^[\w. ]+?(?=App Data)/)?.[0]);

  beforeEach(() => {
    vi.resetAllMocks();
    mockEvents.hygieneScanProgressEvent.listen.mockResolvedValue(() => {});
  });

  it("shows what grew, shrank, or is new since the earlier scan", () => {
    const row = (name: string, bytes: number, before: number | null) => ({
      ...radarFolder,
      id: name,
      name,
      path: `C:\\${name}`,
      bytes,
      earlier: earlier(before),
    });
    renderSpaceTab(false, {
      spaceRadar: [
        row("Big", 9 * GB, 9 * GB - 1024),
        row("Shrunk", 5 * GB, 6 * GB),
        row("New", 4 * GB, null),
        row("Grown", 3 * GB, 0.5 * GB),
        { ...radarFolder, id: "Capped", name: "Capped", bytes: 2 * GB },
      ],
    });

    expect(screen.getByText(/in 5 places/)).toHaveTextContent(
      "23.0 GB in 5 places, compared with Dec 12, 2025",
    );
    expect(screen.getByText("First seen")).toBeInTheDocument();
    expect(screen.getByText(/Grew by/).parentElement).toHaveTextContent(
      "Grew by +2.5 GB",
    );
    // Changes that small are normal use.
    expect(screen.getAllByText(/Grew by|Shrank by/)).toHaveLength(2);
    expect(rowNames()).toEqual(["Big", "Shrunk", "New", "Grown", "Capped"]);

    fireEvent.click(screen.getByRole("button", { name: "Grew most" }));
    expect(rowNames()).toEqual(["New", "Grown", "Big", "Shrunk", "Capped"]);
  });

  it("offers no comparison after the first scan", () => {
    renderSpaceTab();
    expect(screen.queryByText(/compared with/)).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Grew most" }),
    ).not.toBeInTheDocument();
  });

  it("names the folders it left out and opens one in the explorer", async () => {
    mockCommands.analyzeHygieneFolder.mockResolvedValue(ok(rootListing));
    mockCommands.closeHygieneFolderAnalysis.mockResolvedValue(ok(null));
    renderSpaceTab(false, {
      spaceCoverage: {
        skipped: [{ name: "Documents", path: "C:\\Users\\me\\Documents" }],
        unreadableFolderCount: 3,
      },
    });

    const note = screen.getByRole("region", { name: "Not Measured" });
    expect(note).toHaveTextContent(
      "Windows did not let Caliber read 3 folders, so some sizes are too low.",
    );
    await press("Look inside Documents");
    expect(mockCommands.analyzeHygieneFolder).toHaveBeenCalledWith(
      expect.any(String),
      "C:\\Users\\me\\Documents",
    );

    // Closing the explorer returns the focus to the folder that was opened.
    await pressBackspace();
    expect(button("Look inside Documents")).toHaveFocus();
  });

  it("shows the capacity of every fixed drive", () => {
    render(
      <StorageOverviewStrip
        overview={{
          driveRoot: "C:\\",
          totalBytes: 100 * GB,
          freeBytes: 40 * GB,
          usedBytes: 60 * GB,
          otherDrives: [
            {
              driveRoot: "D:\\",
              totalBytes: 200 * GB,
              freeBytes: 10 * GB,
              usedBytes: 190 * GB,
            },
          ],
          recycleBinBytes: 0,
          recycleBinItems: 0,
          capturedAt: "2026-12-31T08:00:00Z",
        }}
        loading={false}
        error={null}
        onRefresh={vi.fn()}
        onOpenRecycleBin={vi.fn()}
      />,
    );
    const bars = screen.getAllByRole("progressbar");
    expect(bars.map((bar) => bar.getAttribute("aria-label"))).toEqual([
      "Drive C:\\ space used",
      "Drive D:\\ space used",
    ]);
    expect(bars.map((bar) => bar.getAttribute("aria-valuenow"))).toEqual([
      "60",
      "95",
    ]);
    expect(screen.getAllByText("Low space")).toHaveLength(1);
  });
});

describe("SpaceTab folder explorer", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mockEvents.hygieneScanProgressEvent.listen.mockResolvedValue(() => {});
    mockCommands.analyzeHygieneFolder.mockResolvedValue(ok(rootListing));
    mockCommands.listHygieneFolder.mockImplementation(
      (_id: string, folder: number) =>
        Promise.resolve(ok(folder === 1 ? childListing : rootListing)),
    );
    mockCommands.closeHygieneFolderAnalysis.mockResolvedValue(ok(null));
    mockCommands.cancelHygieneScan.mockResolvedValue(ok(null));
  });

  it("ranks subfolders and files together and explains what the list leaves out", async () => {
    renderSpaceTab();
    // Only folders can be opened.
    expect(
      screen.queryByRole("button", { name: "Look inside setup.exe" }),
    ).not.toBeInTheDocument();

    await lookInside();

    expect(mockCommands.analyzeHygieneFolder).toHaveBeenCalledWith(
      analysisId(),
      "C:\\Local\\JetBrains",
    );
    expect(screen.getByRole("heading", { name: "JetBrains" })).toHaveFocus();
    const rows = within(
      screen.getByRole("list", { name: "Folder contents" }),
    ).getAllByRole("listitem");
    expect(rows.map((row) => row.textContent)).toEqual([
      expect.stringMatching(/^IntelliJ1,000 files · changed today5\.0 GB63%/),
      expect.stringMatching(/^index\.dbchanged 3d ago2\.0 GB25%/),
      expect.stringMatching(/^logs1 file20\.5 MB<1%/),
    ]);
    expect(within(rows[1]!).queryByRole("button", { name: "index.db" })).toBeNull();
    expect(
      screen.getByText("3 smaller files not listed: 512.0 MB."),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/^Space Radar shows 6\.0 GB here/),
    ).toBeInTheDocument();

    fireEvent.click(button("Show index.db in folder"));
    expect(onRevealPath).toHaveBeenCalledWith("C:\\Local\\JetBrains\\index.db");
    // The explorer can look and copy, never delete.
    expect(
      screen.queryByRole("button", { name: /delete|clean|remove/i }),
    ).not.toBeInTheDocument();
  });

  it("goes down with the row and up with Backspace, and keeps the keyboard focus in place", async () => {
    renderSpaceTab();
    await lookInside();

    await press("IntelliJ");
    expect(mockCommands.listHygieneFolder).toHaveBeenLastCalledWith(
      analysisId(),
      1,
    );
    expect(screen.getByRole("heading", { name: "IntelliJ" })).toHaveFocus();
    expect(screen.getByText("This folder is empty.")).toBeInTheDocument();
    const path = screen.getByRole("navigation", { name: "Folder path" });
    expect(
      within(path).getByRole("button", { name: "JetBrains" }),
    ).toBeInTheDocument();

    await pressBackspace();
    expect(button("IntelliJ")).toHaveFocus();
    expect(mockCommands.closeHygieneFolderAnalysis).not.toHaveBeenCalled();

    const id = analysisId();
    await pressBackspace();
    expect(mockCommands.closeHygieneFolderAnalysis).toHaveBeenCalledExactlyOnceWith(
      id,
    );
    expect(button("Look inside JetBrains")).toHaveFocus();
  });

  it("shows progress of its own analysis and returns to the radar row when cancelled", async () => {
    let report: (event: { payload: HygieneScanProgressEvent }) => void = () => {};
    mockEvents.hygieneScanProgressEvent.listen.mockImplementation((listener) => {
      report = listener;
      return Promise.resolve(() => {});
    });
    let finish: (result: unknown) => void = () => {};
    mockCommands.analyzeHygieneFolder.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    renderSpaceTab();
    await lookInside();

    const progress = (scanId: string, scannedItems: number) =>
      report({
        payload: {
          progress: {
            scanId,
            finishedLocations: 0,
            totalLocations: 1,
            scannedItems,
            measuredBytes: GB,
            currentLocation: "JetBrains",
            targets: [],
            projectArtifacts: [],
            spaceRadar: [],
          },
        },
      });
    act(() => {
      progress(analysisId(), 1234);
      progress("another scan", 99);
    });
    expect(screen.getByText("Measuring JetBrains")).toBeInTheDocument();
    expect(screen.getByText("1,234 items · 1.0 GB")).toBeInTheDocument();

    fireEvent.click(button("Cancel scan"));
    expect(mockCommands.cancelHygieneScan).toHaveBeenCalledWith(analysisId());
    expect(screen.getByText("Cancelling scan...")).toBeInTheDocument();
    await act(async () => finish(ok(null)));
    expect(button("Look inside JetBrains")).toHaveFocus();
  });

  it("frees the analysis when the tab closes and ignores its late result", async () => {
    let finish: (result: unknown) => void = () => {};
    mockCommands.analyzeHygieneFolder.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    const { unmount } = renderSpaceTab();
    await lookInside();
    const id = analysisId();
    unmount();
    expect(mockCommands.closeHygieneFolderAnalysis).toHaveBeenCalledExactlyOnceWith(
      id,
    );
    await act(async () => finish(ok(rootListing)));
    expect(screen.queryByText("IntelliJ")).not.toBeInTheDocument();
  });

  it("opens a chosen folder and shows why one is refused", async () => {
    mockCommands.pickHygieneSpaceFolder.mockResolvedValue(ok("C:\\Windows"));
    mockCommands.analyzeHygieneFolder.mockResolvedValue({
      status: "error",
      error: {
        code: "path_not_allowed",
        category: "user",
        message: "Caliber cannot look into 'C:\\Windows'.",
        detail: null,
        recoverable: true,
      },
    });
    renderSpaceTab();
    await press("Analyze Folder...");
    expect(screen.getByRole("alert")).toHaveTextContent(
      "Caliber cannot look into 'C:\\Windows'.",
    );
    expect(button("Analyze Folder...")).toHaveFocus();

    // Closing the dialog without a choice changes nothing.
    mockCommands.pickHygieneSpaceFolder.mockResolvedValue(ok(null));
    await press("Analyze Folder...");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(mockCommands.analyzeHygieneFolder).toHaveBeenCalledTimes(1);
  });

  it("measures nothing when the folder is chosen after the tab has closed", async () => {
    let choose: (result: unknown) => void = () => {};
    mockCommands.pickHygieneSpaceFolder.mockReturnValue(
      new Promise((resolve) => {
        choose = resolve;
      }),
    );
    const { unmount } = renderSpaceTab();
    await press("Analyze Folder...");
    unmount();
    await act(async () => choose(ok("D:\\Videos")));
    expect(mockCommands.analyzeHygieneFolder).not.toHaveBeenCalled();
  });

  it("says why a size can be too low", async () => {
    mockCommands.analyzeHygieneFolder.mockResolvedValue(
      ok({
        ...rootListing,
        files: null,
        capped: true,
        unreadableFolderCount: 1,
        skippedLinkCount: 2,
        unlistedFolderCount: 5,
        unlistedFolderBytes: GB,
      }),
    );
    renderSpaceTab();
    await lookInside();
    for (const note of [
      "5 smaller folders not listed: 1.0 GB.",
      "The files directly in this folder can no longer be read.",
      "This folder has too many items to measure completely, so its size is too low.",
      "1 folder could not be read, so the real size can be larger.",
      "2 link or cloud items not counted, because the data is stored elsewhere.",
    ]) {
      expect(screen.getByText(note)).toBeInTheDocument();
    }
  });

  it("does not open folders while Space Radar is still measuring", () => {
    renderSpaceTab(true);
    expect(button("Look inside JetBrains")).toBeDisabled();
    expect(button("Analyze Folder...")).toBeDisabled();
  });

  it("disables Analyze Folder while the native folder picker is open and ignores duplicate clicks", async () => {
    let resolvePick: (result: unknown) => void = () => {};
    mockCommands.pickHygieneSpaceFolder.mockReturnValue(
      new Promise((resolve) => {
        resolvePick = resolve;
      }),
    );

    renderSpaceTab();
    const analyzeBtn = button("Analyze Folder...");
    await act(async () => {
      fireEvent.click(analyzeBtn);
      fireEvent.click(analyzeBtn);
    });

    expect(mockCommands.pickHygieneSpaceFolder).toHaveBeenCalledTimes(1);
    expect(analyzeBtn).toBeDisabled();
    expect(button("Look inside JetBrains")).toBeDisabled();

    await act(async () => resolvePick(ok(null)));
    expect(analyzeBtn).toBeEnabled();
    expect(button("Look inside JetBrains")).toBeEnabled();
  });

  it("ignores repeating Backspace, modified Backspace, and Backspace inside editable controls", async () => {
    renderSpaceTab();
    await lookInside();
    await press("IntelliJ");
    expect(screen.getByRole("heading", { name: "IntelliJ" })).toBeInTheDocument();

    const heading = screen.getByRole("heading", { name: "IntelliJ" });
    const listCallsBefore = mockCommands.listHygieneFolder.mock.calls.length;

    await act(async () => {
      fireEvent.keyDown(heading, { key: "Backspace", repeat: true });
      fireEvent.keyDown(heading, { key: "Backspace", altKey: true });
      fireEvent.keyDown(heading, { key: "Backspace", ctrlKey: true });
      fireEvent.keyDown(heading, { key: "Backspace", metaKey: true });
      fireEvent.keyDown(heading, { key: "Backspace", shiftKey: true });
    });

    expect(mockCommands.listHygieneFolder).toHaveBeenCalledTimes(listCallsBefore);
    expect(screen.getByRole("heading", { name: "IntelliJ" })).toBeInTheDocument();

    // Backspace inside an editable control within the explorer must not navigate up.
    const section = heading.closest("section")!;
    const input = document.createElement("input");
    section.appendChild(input);
    input.focus();
    await act(async () => {
      fireEvent.keyDown(input, { key: "Backspace" });
    });
    expect(mockCommands.listHygieneFolder).toHaveBeenCalledTimes(listCallsBefore);
    input.remove();

    // Plain non-repeating Backspace still navigates up cleanly.
    heading.focus();
    await pressBackspace();
    expect(mockCommands.listHygieneFolder).toHaveBeenCalledTimes(
      listCallsBefore + 1,
    );
    expect(button("IntelliJ")).toHaveFocus();
  });
});
