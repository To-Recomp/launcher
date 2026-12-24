import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "node:test";

const root = join(import.meta.dirname, "..");
const read = (path) => readFileSync(join(root, path), "utf8");
const json = (path) => JSON.parse(read(path));

const stable = json("release-please-config.json");
const rc = json("release-please-config.rc.json");
const pkg = stable.packages["."];
const version = read("Cargo.toml").match(/^version = "(.+)"$/m)[1];

describe("release-please configuration", () => {
  it("has a stable and an rc channel that differ only by `prerelease`", () => {
    assert.equal(pkg.prerelease, false);
    assert.equal(rc.packages["."].prerelease, true);
    assert.deepEqual({ ...rc, packages: { ".": { ...rc.packages["."], prerelease: false } } }, stable);
  });

  it("starts from the version the app has now", () => {
    assert.deepEqual(json(".release-please-manifest.json"), { ".": version });
  });

  // The `rust` release type edits Cargo.toml and Cargo.lock itself; the spec is the only extra file.
  it("updates every file that carries the version, each one holding it today", () => {
    assert.equal(pkg["release-type"], "rust");
    assert.deepEqual(pkg["extra-files"], [{ type: "generic", path: "packaging/rpm/to-recomp-launcher.spec" }]);
    assert.ok(read("Cargo.lock").includes(`name = "to-recomp-launcher"\nversion = "${version}"`));
    // The spec is edited through markers, not a path in the config.
    assert.match(
      read("packaging/rpm/to-recomp-launcher.spec"),
      new RegExp(`# x-release-please-start-version\\n%global upstream_version ${version.replaceAll(".", "\\.")}\\n# x-release-please-end`),
    );
  });

  it("numbers release candidates like the existing tags (rc.1, rc.2…)", () => {
    assert.equal(pkg.versioning, "prerelease");
    assert.equal(pkg["prerelease-type"], "rc.1");
    assert.equal(pkg["include-component-in-tag"], false);
  });
});
