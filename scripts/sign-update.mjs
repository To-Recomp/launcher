// Signs release assets for the launcher's self-update, in the format `tauri signer sign` wrote:
// a minisign signature file, base64-encoded once more, in `<asset>.sig`. The launcher checks it
// against the public key it was built with (src/updater.rs); installed launchers of the Tauri
// releases check it the same way.
//
//   TAURI_SIGNING_PRIVATE_KEY=<base64 of the minisign secret key file> \
//   TAURI_SIGNING_PRIVATE_KEY_PASSWORD=<password> \
//   node scripts/sign-update.mjs release-assets/To-Recomp-Launcher_0.4.0_linux-x86_64.AppImage ...
//
// Only Node's own crypto is used: no package to install, no minisign binary.

import { createHash, createPrivateKey, createPublicKey, scryptSync, sign, verify } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { pathToFileURL } from "node:url";

const ED25519_PKCS8 = Buffer.from("302e020100300506032b657004220420", "hex"); // + the 32-byte seed
const ED25519_SPKI = Buffer.from("302a300506032b6570032100", "hex"); // + the 32-byte public key
const UNTRUSTED_COMMENT = "signature from tauri secret key";

const text = (base64) => Buffer.from(base64.trim(), "base64").toString("utf8");
const line = (file, n) => file.split(/\r?\n/)[n] ?? "";

/** scrypt cost parameters from minisign's (opslimit, memlimit), as libsodium derives them. */
export function scryptParams(opslimit, memlimit) {
  const r = 8n;
  opslimit = opslimit < 32768n ? 32768n : opslimit;
  let log2 = 1n;
  let p = 1n;
  if (opslimit < memlimit / 32n) {
    const maxn = opslimit / (r * 4n);
    while (log2 < 63n && 1n << log2 <= maxn / 2n) log2++;
  } else {
    const maxn = memlimit / (r * 128n);
    while (log2 < 63n && 1n << log2 <= maxn / 2n) log2++;
    const maxrp = (opslimit / 4n) / (1n << log2);
    p = (maxrp < 0x3fffffffn ? maxrp : 0x3fffffffn) / r;
  }
  if (log2 > 20n || p > 0x3fffffffn || p < 1n) throw new Error("The secret key's scrypt parameters are out of range.");
  return { N: Number(1n << log2), r: Number(r), p: Number(p) };
}

/** The 104 bytes (key id, secret key, checksum) a password encrypts, xor-ed with a scrypt stream. */
function keyStream(password, salt, opslimit, memlimit) {
  const { N, r, p } = scryptParams(opslimit, memlimit);
  return scryptSync(password, salt, 104, { N, r, p, maxmem: 128 * N * r * p + (1 << 20) });
}

/**
 * Decrypts a minisign secret key file (as `tauri signer generate` writes it, base64-encoded or
 * not) into the key id and the Ed25519 private key.
 */
export function readSecretKey(base64KeyFile, password) {
  const file = text(base64KeyFile);
  const bytes = Buffer.from(line(file, 1).trim(), "base64");
  if (bytes.length !== 158) throw new Error("The signing key is not a minisign secret key.");
  if (bytes.toString("latin1", 0, 2) !== "Ed") throw new Error("Only Ed25519 signing keys are supported.");
  if (bytes.toString("latin1", 2, 4) !== "Sc" || bytes.toString("latin1", 4, 6) !== "B2") {
    throw new Error("The signing key is not encrypted with scrypt: generate it with `tauri signer generate`.");
  }
  const stream = keyStream(password, bytes.subarray(6, 38), bytes.readBigUInt64LE(38), bytes.readBigUInt64LE(46));
  const plain = Buffer.alloc(104);
  for (let i = 0; i < 104; i++) plain[i] = bytes[54 + i] ^ stream[i];
  const keyId = plain.subarray(0, 8);
  const secret = plain.subarray(8, 72); // seed, then public key
  const seed = secret.subarray(0, 32);
  const privateKey = createPrivateKey({ key: Buffer.concat([ED25519_PKCS8, seed]), format: "der", type: "pkcs8" });
  const derived = createPublicKey(privateKey).export({ format: "der", type: "spki" }).subarray(-32);
  if (!derived.equals(secret.subarray(32))) throw new Error("Wrong password for the signing key.");
  return { keyId, privateKey };
}

/** The content of a `.sig` file: the base64 of a minisign signature file. */
export function signAsset(data, fileName, keyFile, password, timestamp = Math.floor(Date.now() / 1000)) {
  const { keyId, privateKey } = readSecretKey(keyFile, password);
  // Pre-hashed ("ED"): the signature is over the BLAKE2b-512 of the file.
  const signature = sign(null, createHash("blake2b512").update(data).digest(), privateKey);
  const trusted = `timestamp:${timestamp}\tfile:${fileName}`;
  const global = sign(null, Buffer.concat([signature, Buffer.from(trusted)]), privateKey);
  const box = [
    `untrusted comment: ${UNTRUSTED_COMMENT}`,
    Buffer.concat([Buffer.from("ED"), keyId, signature]).toString("base64"),
    `trusted comment: ${trusted}`,
    global.toString("base64"),
    "",
  ].join("\n");
  return Buffer.from(box).toString("base64");
}

/**
 * Checks a `.sig` content against `data` and a public key file (base64-encoded as well, as in
 * UPDATER_PUBKEY): what the launcher does before installing an update.
 */
export function verifyAsset(data, sigContent, base64PublicKeyFile) {
  const pub = Buffer.from(line(text(base64PublicKeyFile), 1), "base64");
  const box = text(sigContent);
  const sig = Buffer.from(line(box, 1), "base64");
  if (pub.length !== 42 || sig.length !== 74) return false;
  if (!pub.subarray(2, 10).equals(sig.subarray(2, 10))) return false; // not this key
  const publicKey = createPublicKey({ key: Buffer.concat([ED25519_SPKI, pub.subarray(10)]), format: "der", type: "spki" });
  const raw = sig.subarray(10);
  const hashed = sig.toString("latin1", 0, 2) === "ED";
  const message = hashed ? createHash("blake2b512").update(data).digest() : data;
  const trusted = line(box, 2).replace(/^trusted comment: /, "");
  return (
    verify(null, message, publicKey, raw) &&
    verify(null, Buffer.concat([raw, Buffer.from(trusted)]), publicKey, Buffer.from(line(box, 3), "base64"))
  );
}

function main(files) {
  const key = process.env.TAURI_SIGNING_PRIVATE_KEY;
  if (!key) throw new Error("TAURI_SIGNING_PRIVATE_KEY is not set.");
  if (files.length === 0) throw new Error("Give the files to sign.");
  const password = process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? "";
  for (const file of files) {
    writeFileSync(`${file}.sig`, signAsset(readFileSync(file), basename(file), key, password));
    console.error(`Signed ${file}`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv.slice(2));
