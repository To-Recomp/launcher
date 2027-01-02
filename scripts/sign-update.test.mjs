import assert from "node:assert/strict";
import { createHash, createPublicKey, generateKeyPairSync, randomBytes, scryptSync } from "node:crypto";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, it } from "node:test";
import { readSecretKey, scryptParams, signAsset, verifyAsset } from "./sign-update.mjs";

const root = join(import.meta.dirname, "..");
const b64 = (text) => Buffer.from(text).toString("base64");

// A key pair in the files `tauri signer generate` writes (minisign's format), encrypted with a
// cheap scrypt setting; returns both files base64-encoded, like the secrets and variables.
function keyPair(password) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const seed = privateKey.export({ format: "der", type: "pkcs8" }).subarray(-32);
  const pk = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const keyId = randomBytes(8);
  const [opslimit, memlimit] = [32768n, 8n * 1024n * 1024n];
  const salt = randomBytes(32);
  const { N, r, p } = scryptParams(opslimit, memlimit);
  const stream = scryptSync(password, salt, 104, { N, r, p });
  const plain = Buffer.concat([keyId, seed, pk, Buffer.alloc(32)]); // the checksum is not read
  const limits = Buffer.alloc(16);
  limits.writeBigUInt64LE(opslimit, 0);
  limits.writeBigUInt64LE(memlimit, 8);
  const secret = Buffer.concat([Buffer.from("EdScB2"), salt, limits, plain.map((byte, i) => byte ^ stream[i])]);
  return {
    secret: b64(`untrusted comment: rsign encrypted secret key\n${secret.toString("base64")}\n`),
    pub: b64(`untrusted comment: minisign public key\n${Buffer.concat([Buffer.from("Ed"), keyId, pk]).toString("base64")}\n`),
  };
}

describe("scryptParams", () => {
  it("derives the cost of the keys minisign writes", () => {
    assert.deepEqual(scryptParams(33554432n, 1073741824n), { N: 2 ** 20, r: 8, p: 1 });
  });
});

describe("a signature file", () => {
  const data = Buffer.from("the AppImage");
  const keys = keyPair("hunter2");

  it("has the layout `tauri signer sign` writes: a base64 minisign file", () => {
    const sig = signAsset(data, "app.AppImage", keys.secret, "hunter2", 1700000000);
    const lines = Buffer.from(sig, "base64").toString().split("\n");
    assert.equal(lines.length, 5);
    assert.equal(lines[0], "untrusted comment: signature from tauri secret key");
    assert.equal(Buffer.from(lines[1], "base64").length, 74);
    assert.equal(Buffer.from(lines[1], "base64").toString("latin1", 0, 2), "ED");
    assert.equal(lines[2], "trusted comment: timestamp:1700000000\tfile:app.AppImage");
    assert.equal(Buffer.from(lines[3], "base64").length, 64);
    assert.equal(lines[4], "");
  });

  it("is accepted for the payload and the key, and for nothing else", () => {
    const sig = signAsset(data, "app.AppImage", keys.secret, "hunter2");
    assert.equal(verifyAsset(data, sig, keys.pub), true);
    assert.equal(verifyAsset(Buffer.from("another file"), sig, keys.pub), false);
    assert.equal(verifyAsset(data, sig, keyPair("x").pub), false);
  });

  it("needs the key's password", () => {
    assert.throws(() => readSecretKey(keys.secret, "wrong"), /Wrong password/);
  });

  it("is checked like a signature of the Tauri signer", () => {
    const fixture = (name) => readFileSync(join(root, "testdata/updater", name));
    const [payload, sig, pub] = [fixture("payload.txt"), fixture("payload.txt.sig"), fixture("key.pub")];
    assert.equal(verifyAsset(payload, sig.toString(), pub.toString()), true);
    assert.equal(verifyAsset(Buffer.from("tampered"), sig.toString(), pub.toString()), false);
  });

  it("is written next to the asset from the command line", () => {
    const dir = mkdtempSync(join(tmpdir(), "sign-"));
    writeFileSync(join(dir, "a.bin"), data);
    execFileSync("node", [join(import.meta.dirname, "sign-update.mjs"), join(dir, "a.bin")], {
      env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: keys.secret, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "hunter2" },
      stdio: "pipe",
    });
    assert.equal(verifyAsset(data, readFileSync(join(dir, "a.bin.sig"), "utf8"), keys.pub), true);
  });
});
