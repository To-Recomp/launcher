import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { buildNotes, parseSubject, previousTag } from "./release-notes.mjs";

describe("parseSubject", () => {
  it("reads the conventional type and scope", () => {
    assert.partialDeepStrictEqual(parseSubject("feat(ui): add a page (#5)"), { type: "feat", scope: "ui", text: "add a page (#5)" });
    assert.partialDeepStrictEqual(parseSubject("fix: crash"), { type: "fix", scope: "" });
  });
  it("files Dependabot bumps under dependencies", () => {
    assert.equal(parseSubject("chore(deps): Bump x from 1 to 2 (#3)").type, "deps");
  });
  it("keeps unknown and free-form subjects", () => {
    assert.equal(parseSubject("Show the real releases (#24)").type, "other");
    assert.equal(parseSubject("weird(x): y").type, "other");
  });
  it("flags breaking changes", () => {
    assert.equal(parseSubject("feat!: drop the old format").breaking, true);
  });
});

describe("buildNotes", () => {
  const commits = [
    { hash: "aaaaaaa1", subject: "feat: settings page (#38)" },
    { hash: "bbbbbbb2", subject: "fix: proxy port (#51)" },
    { hash: "ccccccc3", subject: "chore: initial repository skeleton" },
  ];

  it("lists every commit by section on a first release", () => {
    const notes = buildNotes({ tag: "v0.1.0", repo: "To-Recomp/launcher", commits });
    assert.ok(notes.includes("First release: all 3 commits"));
    assert.ok(notes.includes("### New features\n\n- settings page (#38)"));
    assert.ok(notes.includes("### Fixes\n\n- proxy port (#51)"));
    // A commit without a PR number shows its short hash.
    assert.ok(notes.includes("- initial repository skeleton (ccccccc)"));
    assert.ok(!notes.includes("Full changelog"));
  });

  it("links the comparison with the previous release", () => {
    const notes = buildNotes({ tag: "v0.2.0", repo: "To-Recomp/launcher", previous: "v0.1.0", commits: commits.slice(0, 1) });
    assert.ok(notes.includes("Changes since v0.1.0: 1 commit."));
    assert.ok(notes.includes("https://github.com/To-Recomp/launcher/compare/v0.1.0...v0.2.0"));
  });
});

describe("with a real git history", () => {
  function repo() {
    const dir = mkdtempSync(join(tmpdir(), "relnotes-"));
    const git = (...a) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@example.org", "-C", dir, ...a], { encoding: "utf8" });
    git("init", "-q");
    return { dir, git };
  }
  const commit = (r, msg) => {
    writeFileSync(join(r.dir, "f"), msg);
    r.git("add", "f");
    r.git("commit", "-q", "-m", msg);
  };

  it("finds the previous tag and lists only the commits after it", () => {
    const r = repo();
    commit(r, "feat: one");
    r.git("tag", "v0.1.0");
    commit(r, "fix: two (#2)");
    commit(r, "docs: three");
    r.git("tag", "v0.2.0-rc.1");
    const out = execFileSync("node", [join(import.meta.dirname, "release-notes.mjs"), "--tag", "v0.2.0-rc.1", "--repo", "o/r"], {
      cwd: r.dir,
      encoding: "utf8",
    });
    assert.ok(out.includes("Changes since v0.1.0: 2 commits."));
    assert.ok(out.includes("- two (#2)"));
    assert.ok(out.includes("- three"));
    assert.ok(!out.includes("one"));
    process.chdir(r.dir);
    assert.equal(previousTag("v0.2.0-rc.1", "v0.2.0-rc.1^"), "v0.1.0");
  });

  it("compares a stable release with the previous stable one, not with a release candidate", () => {
    const r = repo();
    commit(r, "feat: one");
    r.git("tag", "v0.1.0-rc.1");
    commit(r, "fix: two");
    r.git("tag", "v0.1.0-rc.2");
    commit(r, "docs: three");
    r.git("tag", "v0.1.0");
    commit(r, "feat: four");
    r.git("tag", "v0.2.0-rc.1");
    commit(r, "fix: five");
    r.git("tag", "v0.2.0");
    process.chdir(r.dir);
    assert.equal(previousTag("v0.1.0", "v0.1.0^"), null); // only candidates before it: the whole history
    assert.equal(previousTag("v0.2.0", "v0.2.0^"), "v0.1.0");
    assert.equal(previousTag("v0.2.0-rc.1", "v0.2.0-rc.1^"), "v0.1.0"); // a candidate follows the newest tag of any kind
  });

  it("lists the whole history when there is no previous tag", () => {
    const r = repo();
    commit(r, "feat: one");
    commit(r, "fix: two");
    r.git("tag", "v0.1.0");
    const out = execFileSync("node", [join(import.meta.dirname, "release-notes.mjs"), "--tag", "v0.1.0", "--repo", "o/r"], {
      cwd: r.dir,
      encoding: "utf8",
    });
    assert.ok(out.includes("First release: all 2 commits"));
  });
});
