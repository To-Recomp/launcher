import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const api = vi.hoisted(() => ({
  librarySnapshot: vi.fn(),
  installGame: vi.fn(),
  prepareInstance: vi.fn(),
  startGame: vi.fn(),
  cancelJob: vi.fn(),
  deleteBuild: vi.fn(),
  confirmDeletion: vi.fn(),
  readInstanceLog: vi.fn(),
  onProgress: vi.fn(),
  onGameExited: vi.fn(),
  pickInput: vi.fn(),
}));
vi.mock("../library/api", () => api);

const releases = vi.hoisted(() => ({ gameReleases: vi.fn() }));
vi.mock("../catalog/releases", async (orig) => ({ ...(await orig<object>()), ...releases }));

const links = vi.hoisted(() => ({ openLink: vi.fn() }));
vi.mock("../diagnostics/api", () => ({ ...links, repositoryUrl: (repository: string) => `https://github.com/${repository}` }));

import { setLocale } from "../i18n/index.svelte";
import { LibraryStore } from "../library/store.svelte";
import type { InstallationView, InstanceState } from "../library/types";
import HomeView from "./HomeView.svelte";
import { eternia } from "./fixtures";

const platform = eternia.platforms[0];
const input = (id: string, kinds = ["file"], optional = false) => ({ id, label: id, role: "disc", optional, kinds, extensions: [] });

function installed(state: InstanceState | null, extra: Partial<InstallationView> = {}): InstallationView {
  return {
    gameId: "toe", repository: "To-Recomp/toe", tag: "v1", inputs: [input("disc1")], prepareLabel: null, canPrepare: true, keepsCopy: false, checksBuild: false,
    instances: state ? [{ id: "ps1", platform: "PS1", state, inputs: {} }] : [], ...extra,
  };
}

const onsettings = vi.fn();

function show(installation: InstallationView | null) {
  const library = new LibraryStore();
  library.installations = installation ? [installation] : [];
  render(HomeView, { game: eternia, platform, library, platformSizing: [], onplatform: () => {}, onsettings });
  return library;
}

beforeEach(() => {
  vi.clearAllMocks();
  releases.gameReleases.mockResolvedValue([]);
});

describe("latest releases", () => {
  it("shows the project's releases, newest first as the featured card", async () => {
    releases.gameReleases.mockResolvedValue([
      { tag: "v1.2.0", name: "Library", publishedAt: "2026-11-21T10:00:00Z", body: "## What's Changed\n* feat(ui): Faster startup by @me in https://github.com/x/y/pull/1\n* fix: Crisper text", prerelease: false },
      { tag: "v1.1.0", name: null, publishedAt: null, body: "", prerelease: false },
    ]);
    show(null);
    expect(await screen.findByText("v1.2.0 · Nov 21, 2026")).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 3, name: "Library" })).toBeInTheDocument();
    expect(screen.getByText("feat(ui): Faster startup")).toBeInTheDocument();
    expect(screen.getByText("fix: Crisper text")).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 3, name: "v1.1.0" })).toBeInTheDocument();
    expect(releases.gameReleases).toHaveBeenCalledWith(eternia.repository);
  });

  it("opens a release on GitHub from the featured card's button and from the 'more' link", async () => {
    releases.gameReleases.mockResolvedValue([
      { tag: "v1.2.0", name: "Library", publishedAt: null, body: "* one\n* two\n* three\n* four", prerelease: false },
    ]);
    show(null);
    await fireEvent.click(await screen.findByRole("button", { name: "View this release on GitHub" }));
    expect(links.openLink).toHaveBeenLastCalledWith("https://github.com/To-Recomp/toe/releases/tag/v1.2.0");
    expect(screen.queryByText("three")).not.toBeInTheDocument(); // two entries per card, the rest is on GitHub
    await fireEvent.click(screen.getByRole("button", { name: "+ 2 more on GitHub" }));
    expect(links.openLink).toHaveBeenCalledTimes(2);
  });

  it("doesn't ask GitHub about a game whose consoles are all planned, since it has no repository yet", async () => {
    const library = new LibraryStore();
    const planned = { ...eternia, platforms: [{ ...platform, state: "planned" as const, maturity: null }] };
    render(HomeView, { game: planned, platform: planned.platforms[0], library, platformSizing: [], onplatform: () => {}, onsettings });
    expect(await screen.findByText("No release has been published yet.")).toBeInTheDocument();
    expect(releases.gameReleases).not.toHaveBeenCalled();
  });

  it("says so when there is no release or GitHub can't be read", async () => {
    show(null);
    expect(await screen.findByText("No release has been published yet.")).toBeInTheDocument();
    cleanup();
    releases.gameReleases.mockRejectedValue("offline");
    show(null);
    expect(await screen.findByText("The releases can't be read right now.")).toBeInTheDocument();
  });
});

describe("discs that are not the tested ones", () => {
  it("asks before going on, in place of the steps, and goes on only when told to", async () => {
    const library = show(installed("needsRebuild"));
    library.confirmation = { gameId: "toe", platform };
    await waitFor(() => expect(screen.getByRole("alert")).toBeInTheDocument());
    expect(screen.getByText("These discs are not the ones we tested")).toBeInTheDocument();
    expect(screen.queryByText("Action status")).not.toBeInTheDocument();

    api.prepareInstance.mockResolvedValue({ id: "ps1", platform: "PS1", state: "ready", inputs: {} });
    api.librarySnapshot.mockResolvedValue([installed("ready")]);
    await fireEvent.click(screen.getByRole("button", { name: "Continue anyway" }));
    expect(api.prepareInstance).toHaveBeenCalledWith("toe", "PS1", {}, true);
    await waitFor(() => expect(screen.queryByRole("alert")).not.toBeInTheDocument());
    expect(screen.getByText("Action status")).toBeInTheDocument(); // nothing is repeated under the steps
  });

  it("builds nothing more when the player declines", async () => {
    const library = show(installed("needsRebuild"));
    library.confirmation = { gameId: "toe", platform };
    await waitFor(() => expect(screen.getByRole("alert")).toBeInTheDocument());
    await fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(api.prepareInstance).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByText("Action status")).toBeInTheDocument();
  });

  it("is about one game only", async () => {
    const library = show(installed("needsRebuild"));
    library.confirmation = { gameId: "other", platform };
    await Promise.resolve();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });
});

describe("HomeView actions", () => {
  it("offers Install for a game that isn't installed", async () => {
    show(null);
    api.installGame.mockResolvedValue(installed(null));
    api.librarySnapshot.mockResolvedValue([]);
    expect(screen.getByText("Install the game to get started.")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Install" }));
    expect(api.installGame).toHaveBeenCalledWith("toe", "To-Recomp/toe");
  });

  it.each([
    [[input("disc1"), input("disc2")], "Choose files"],
    [[input("disc1")], "Choose file"],
    [[input("game", ["folder"])], "Choose folder"],
    [[input("dlc", ["file"], true)], "Prepare"],
  ])("asks for the files of an unprepared instance: %#", (inputs, label) => {
    show(installed(null, { inputs }));
    expect(screen.getByRole("button", { name: label })).toBeInTheDocument();
  });

  it("offers to prepare, not to choose files, once the settings gave every required file", () => {
    show(installed("notPrepared", {
      inputs: [input("disc1"), input("disc2")],
      instances: [{ id: "ps1", platform: "PS1", state: "notPrepared", inputs: { disc1: "/a.iso", disc2: "/b.iso" } }],
    }));
    expect(screen.getByRole("button", { name: "Prepare" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Choose files" })).not.toBeInTheDocument();
  });

  it("plays a ready instance and can prepare it again", async () => {
    show(installed("ready"));
    api.startGame.mockResolvedValue(undefined);
    expect(screen.getByText("Ready to play.")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Play" }));
    expect(api.startGame).toHaveBeenCalledWith("toe", "PS1");
  });

  it("offers an update when a newer release exists, then Rebuild once it is downloaded", async () => {
    const library = show(installed("ready", { keepsCopy: true }));
    expect(screen.queryByRole("button", { name: "Update" })).not.toBeInTheDocument();

    library.latest["toe"] = "v2";
    expect(await screen.findByText("v2 is available (installed: v1). Update, then rebuild the game.")).toBeInTheDocument();
    api.installGame.mockResolvedValue(installed("needsRebuild", { tag: "v2", keepsCopy: true }));
    api.librarySnapshot.mockResolvedValue([installed("needsRebuild", { tag: "v2", keepsCopy: true })]);
    await fireEvent.click(screen.getByRole("button", { name: "Update" }));
    expect(api.installGame).toHaveBeenCalledWith("toe", "To-Recomp/toe");

    expect(await screen.findByRole("button", { name: "Rebuild" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Update" })).not.toBeInTheDocument();
    expect(screen.getByText("The game needs a new build.")).toBeInTheDocument();
  });

  it("opens the game's settings once the game is installed, not before", async () => {
    show(null);
    expect(screen.queryByRole("button", { name: "More actions" })).not.toBeInTheDocument(); // no menu, so no settings
    cleanup();
    show(installed(null)); // installed, not prepared: the settings are where its files are chosen
    await fireEvent.click(screen.getByRole("button", { name: "More actions" }));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Game settings" }));
    expect(onsettings).toHaveBeenCalledOnce();
    expect(screen.queryByRole("menu")).not.toBeInTheDocument(); // the menu closes
  });

  it("says an update needs a new build, and offers Rebuild when the instance kept what it needs", () => {
    show(installed("needsRebuild", { keepsCopy: true }));
    expect(screen.getByText("The game needs a new build.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Rebuild" })).toBeInTheDocument();
  });

  it("deletes the build of a prepared instance from the main button's menu, only after the player confirms", async () => {
    const library = show(installed("ready"));
    api.librarySnapshot.mockResolvedValue([installed(null)]);
    api.deleteBuild.mockResolvedValue(undefined);

    api.confirmDeletion.mockResolvedValue(false);
    await fireEvent.click(screen.getByRole("button", { name: "More actions" }));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Delete the build" }));
    await waitFor(() => expect(api.confirmDeletion).toHaveBeenCalledTimes(1));
    expect(api.deleteBuild).not.toHaveBeenCalled();

    api.confirmDeletion.mockResolvedValue(true);
    await fireEvent.click(screen.getByRole("button", { name: "More actions" }));
    await fireEvent.click(screen.getByRole("menuitem", { name: "Delete the build" }));
    await waitFor(() => expect(api.deleteBuild).toHaveBeenCalledWith("toe", "PS1"));
    await waitFor(() => expect(library.status?.text).toMatch(/build of .* was deleted/));
  });

  it("offers no build to delete before the game is prepared, only its settings", async () => {
    show(installed(null));
    await fireEvent.click(screen.getByRole("button", { name: "More actions" }));
    expect(screen.getByRole("menuitem", { name: "Game settings" })).toBeInTheDocument();
    expect(screen.queryByRole("menuitem", { name: "Delete the build" })).not.toBeInTheDocument();
  });
});

describe("HomeView status", () => {
  const tones: [string, LibraryStore["status"], string][] = [
    ["no message", null, "idle"],
    ["an error", { tone: "error", text: "Boom" }, "error"],
    ["a success", { tone: "success", text: "Done" }, "success"],
    ["an info message", { tone: "info", text: "Closed" }, "info"],
  ];
  it.each(tones)("gives %s one tint, shared by its icon, border and background", (_name, status, tone) => {
    const library = show(installed("ready"));
    library.status = status;
    return waitFor(() => expect(screen.getByRole("status")).toHaveClass("status", tone));
  });

  it("shows progress with a way to cancel while a job runs", async () => {
    const library = show(installed(null));
    library.progress["prepare:toe/ps1"] = { job: "prepare:toe/ps1", fraction: 0.4, message: "Compiling" };
    expect(await screen.findByText("Compiling · 40%")).toBeInTheDocument();
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "40");
    expect(screen.getByRole("button", { name: "Choose file" })).toBeDisabled();
    await fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(api.cancelJob).toHaveBeenCalledWith("prepare:toe/ps1");
  });

  it("lists the tasks of the running step with their progress", async () => {
    const library = show(installed(null));
    const job = "prepare:toe/ps1";
    library.progress[job] = { job, fraction: 0.6, message: "Compiling the game" };
    library.tasks[job] = [
      { id: "verify", title: "Checking the discs", index: 1, count: 3, state: "ok", fraction: 1, text: "", seconds: 36.6 },
      { id: "extract", title: "Copying the game files", index: 2, count: 3, state: "skipped", fraction: null, text: "", seconds: 0 },
      { id: "compile", title: "Compiling the game", index: 3, count: 3, state: "running", fraction: 0.25, text: "12/48 files", seconds: null },
    ];
    const list = await screen.findByRole("list", { name: "Tasks" });
    const items = Array.from(list.querySelectorAll("li"));
    expect(items).toHaveLength(3);
    expect(items[0]).toHaveTextContent("1/3 Checking the discs");
    expect(items[0]).toHaveTextContent("37 s");
    expect(items[1]).toHaveTextContent("Skipped");
    expect(items[2]).toHaveTextContent("25%");
    expect(items[2]).toHaveTextContent("12/48 files");
    expect(screen.getByRole("progressbar", { name: "Compiling the game" })).toHaveAttribute("aria-valuenow", "25");
  });

  it("shows the preparation's log live while it runs, and keeps the last lines when it ends", async () => {
    const library = show(installed(null));
    const job = "prepare:toe/ps1";
    library.progress[job] = { job, fraction: 0.4, message: "Compiling" };
    api.readInstanceLog.mockResolvedValue("stage-start compile 4/5 Building the game");
    await fireEvent.click(await screen.findByRole("button", { name: "Live log" }));
    expect(await screen.findByLabelText("Log")).toHaveTextContent("stage-start compile");
    expect(api.readInstanceLog).toHaveBeenCalledWith("toe", "PS1", "prepare");
    expect(screen.getByRole("button", { name: "Hide live log" })).toHaveAttribute("aria-pressed", "true");

    api.readInstanceLog.mockResolvedValue("stage-start compile 4/5 Building the game\nresult ready 0 done");
    delete library.progress[job];
    await waitFor(() => expect(screen.getByLabelText("Log")).toHaveTextContent("result ready 0 done"));
    expect(screen.queryByRole("button", { name: /live log/i })).not.toBeInTheDocument();
  });

  it("shows the last result and the logs on demand", async () => {
    const library = show(installed("ready"));
    library.status = { tone: "error", text: "The preparation failed (exit code 7)." };
    expect(await screen.findByText("The preparation failed (exit code 7).")).toBeInTheDocument();

    api.readInstanceLog.mockResolvedValue("progress 0.1 Reading\ndisc is unreadable");
    await fireEvent.click(screen.getByRole("button", { name: "Preparation log" }));
    expect(await screen.findByLabelText("Log")).toHaveTextContent("disc is unreadable");
    expect(api.readInstanceLog).toHaveBeenCalledWith("toe", "PS1", "prepare");
    await fireEvent.click(screen.getByRole("button", { name: "Game log" }));
    expect(api.readInstanceLog).toHaveBeenLastCalledWith("toe", "PS1", "game");
  });

  it("toggles the log with its button, a followed one included, which then isn't re-read", async () => {
    const library = show(installed("ready"));
    api.readInstanceLog.mockResolvedValue("a line");
    await fireEvent.click(await screen.findByRole("button", { name: "Preparation log" }));
    expect(await screen.findByLabelText("Log")).toHaveTextContent("a line");
    expect(screen.getByRole("button", { name: "Preparation log" })).toHaveAttribute("aria-pressed", "true");
    await fireEvent.click(screen.getByRole("button", { name: "Preparation log" }));
    expect(screen.queryByLabelText("Log")).not.toBeInTheDocument();
    expect(library.log).toBeNull();

    // The live log button closes the live log of a running preparation and stops it.
    library.progress["prepare:toe/ps1"] = { job: "prepare:toe/ps1", fraction: 0.2, message: "Compiling" };
    await fireEvent.click(await screen.findByRole("button", { name: "Live log" }));
    expect(await screen.findByLabelText("Log")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Hide live log" }));
    expect(screen.queryByLabelText("Log")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Live log" })).toHaveAttribute("aria-pressed", "false");
  });
});

describe("HomeView availability", () => {
  it("says the state of an unavailable console in the interface language", async () => {
    setLocale("fr");
    const library = new LibraryStore();
    const planned = { platform: "Windows", regions: ["Worldwide"], state: "planned" as const, maturity: null, releaseYear: 2012, year: 2012 };
    render(HomeView, { game: { ...eternia, platforms: [platform, planned] }, platform, library, platformSizing: [], onplatform: () => {}, onsettings });
    await fireEvent.click(screen.getByRole("combobox", { name: "Plateforme" }));
    expect(screen.getByRole("option", { name: /Windows/ })).toHaveTextContent("Prévue");
    setLocale("en");
  });

  it.each([
    ["planned", "This console is planned: nothing to install yet."],
    ["in-progress", "This console is in progress: there is nothing to install yet."],
    ["unsupported", "This console isn't supported."],
  ] as const)("can't install or prepare a %s console, and says why", (state, hint) => {
    const library = new LibraryStore();
    library.installations = [installed(null)];
    render(HomeView, { game: eternia, platform: { ...platform, state, maturity: null }, library, platformSizing: [], onplatform: () => {}, onsettings });
    expect(screen.getByText(hint)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Choose file" })).toBeDisabled();
  });

  it("lists consoles only in the selector, each with the year the game came out on it", async () => {
    const library = new LibraryStore();
    const other = (name: string, state: "planned" | "in-progress" | "unsupported", year: number) => ({ platform: name, regions: ["Worldwide"], state, maturity: null, releaseYear: year, year });
    const game = { ...eternia, platforms: [platform, other("Windows", "planned", 2012), other("Switch", "in-progress", 2013), other("Xbox", "unsupported", 2014)] };
    const onplatform = vi.fn();
    render(HomeView, { game, platform, library, platformSizing: [], onplatform, onsettings });
    await fireEvent.click(screen.getByRole("combobox", { name: "Platform" }));
    expect(screen.getAllByRole("option").map((o) => o.textContent?.trim())).toEqual([
      "2000 · PS1 Alpha", "2012 · Windows Planned", "2013 · Switch In progress", "2014 · Xbox Unsupported",
    ]);
    // A console the game isn't available on says why, is listed but can't be chosen.
    expect(screen.getByRole("option", { name: /Windows/ })).toHaveAttribute("aria-disabled", "true");
    expect(screen.getByRole("option", { name: /PS1/ })).not.toHaveAttribute("aria-disabled");
    await fireEvent.click(screen.getByRole("option", { name: /Windows/ }));
    expect(onplatform).not.toHaveBeenCalled();
    expect(screen.getByRole("listbox")).toBeInTheDocument(); // still open: nothing was chosen
  });
});

describe("HomeView platform selector state", () => {
  it("says a console's state in the closed control too, when it isn't playable", () => {
    const library = new LibraryStore();
    const planned = { ...platform, state: "planned" as const, maturity: null };
    render(HomeView, { game: { ...eternia, platforms: [planned] }, platform: planned, library, platformSizing: [], onplatform: () => {}, onsettings });
    expect(screen.getByRole("combobox", { name: "Platform" })).toHaveTextContent("Planned");
  });
});

describe("HomeView platform maturity", () => {
  it("says Alpha or Beta next to a playable console, nothing for Stable, and keeps it selectable", async () => {
    const library = new LibraryStore();
    const playable = (name: string, maturity: "alpha" | "beta" | "stable", year: number) => ({ platform: name, regions: ["Japan"], state: "playable" as const, maturity, releaseYear: year, year });
    const game = { ...eternia, platforms: [playable("PS3", "alpha", 2012), playable("Wii", "beta", 2008), playable("PS1", "stable", 2000)] };
    const onplatform = vi.fn();
    render(HomeView, { game, platform: game.platforms[1], library, platformSizing: [], onplatform, onsettings });
    expect(screen.getByRole("combobox", { name: "Platform" })).toHaveTextContent("Beta"); // closed control
    await fireEvent.click(screen.getByRole("combobox", { name: "Platform" }));
    expect(screen.getAllByRole("option").map((o) => o.textContent?.trim())).toEqual(["2012 · PS3 Alpha", "2008 · Wii Beta", "2000 · PS1"]);
    for (const option of screen.getAllByRole("option")) expect(option).not.toHaveAttribute("aria-disabled");
    await fireEvent.click(screen.getByRole("option", { name: /PS3/ }));
    expect(onplatform).toHaveBeenCalledWith("PS3");
  });
});

describe("HomeView diagnostic file", () => {
  it("offers Create diagnostic file after a failure of this game only, when nothing is running", async () => {
    const library = show(installed("ready"));
    expect(screen.queryByRole("button", { name: "Create diagnostic file" })).not.toBeInTheDocument();

    library.failure = { context: "game", gameId: "other", error: "x" };
    await Promise.resolve();
    expect(screen.queryByRole("button", { name: "Create diagnostic file" })).not.toBeInTheDocument();

    library.failure = { context: "game", gameId: "toe", platform, error: "The game stopped with exit code 3." };
    const button = await screen.findByRole("button", { name: "Create diagnostic file" });
    const report = vi.spyOn(library, "reportFailure").mockResolvedValue();
    await fireEvent.click(button);
    expect(report).toHaveBeenCalledWith(eternia, platform);

    library.progress["game:toe/ps1"] = { job: "game:toe/ps1", fraction: null, message: "running" };
    await waitFor(() => expect(screen.queryByRole("button", { name: "Create diagnostic file" })).not.toBeInTheDocument());
  });
});
