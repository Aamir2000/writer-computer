#!/usr/bin/env node
/**
 * Generate (or merge into) a Tauri v2 updater manifest for Windows x64.
 *
 * Usage:
 *   node scripts/build-windows-updater-manifest.mjs \
 *     --version 0.8.0 \
 *     --tag v0.8.0 \
 *     --repo owner/writer-computer \
 *     --bundle-dir apps/desktop/src-tauri/target/release/bundle \
 *     --output apps/desktop/src-tauri/target/release/bundle/latest-windows.json \
 *     [--merge path/to/existing/latest.json]
 */

import fs from "node:fs";
import path from "node:path";

function parseArgs(argv) {
  const args = {};
  for (let i = 0; i < argv.length; i += 1) {
    const key = argv[i];
    if (!key.startsWith("--")) continue;
    const name = key.slice(2);
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`Missing value for --${name}`);
    }
    args[name] = value;
    i += 1;
  }
  return args;
}

function findFirstMatch(dir, suffix) {
  if (!fs.existsSync(dir)) return null;
  const entries = fs.readdirSync(dir).sort();
  const match = entries.find((name) => name.endsWith(suffix));
  return match ? path.join(dir, match) : null;
}

export function buildWindowsUpdaterManifest({
  version,
  tag,
  repo,
  bundleDir,
  pubDate = new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
  notes = `Writer ${tag}`,
  existingManifest = null,
}) {
  const nsisDir = path.join(bundleDir, "nsis");
  const msiDir = path.join(bundleDir, "msi");

  const nsisExe = findFirstMatch(nsisDir, "-setup.exe");
  const nsisSig = nsisExe ? `${nsisExe}.sig` : null;
  const msiFile = findFirstMatch(msiDir, ".msi");
  const msiSig = msiFile ? `${msiFile}.sig` : null;

  const platforms = {
    ...existingManifest?.platforms,
  };

  if (nsisExe && nsisSig && fs.existsSync(nsisSig)) {
    const entry = {
      signature: fs.readFileSync(nsisSig, "utf8").trim(),
      url: `https://github.com/${repo}/releases/download/${tag}/${path.basename(nsisExe)}`,
    };
    platforms["windows-x86_64"] = entry;
    platforms["windows-x86_64-nsis"] = entry;
  }

  if (msiFile && msiSig && fs.existsSync(msiSig)) {
    const entry = {
      signature: fs.readFileSync(msiSig, "utf8").trim(),
      url: `https://github.com/${repo}/releases/download/${tag}/${path.basename(msiFile)}`,
    };
    platforms["windows-x86_64-msi"] = entry;
    if (!platforms["windows-x86_64"]) {
      platforms["windows-x86_64"] = entry;
    }
  }

  if (!platforms["windows-x86_64"]) {
    throw new Error(
      `No signed Windows updater artifacts found under ${bundleDir} (expected nsis/*-setup.exe.sig or msi/*.msi.sig).`,
    );
  }

  return {
    version,
    notes: existingManifest?.notes ?? notes,
    pub_date: existingManifest?.pub_date ?? pubDate,
    platforms,
  };
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  const version = args.version;
  const tag = args.tag || (version ? `v${version}` : "");
  const repo = args.repo;
  const bundleDir = args["bundle-dir"];
  const output = args.output;
  const mergePath = args.merge;

  if (!version || !tag || !repo || !bundleDir || !output) {
    console.error(
      "Usage: build-windows-updater-manifest.mjs --version <ver> --tag <tag> --repo <owner/repo> --bundle-dir <dir> --output <file> [--merge <existing.json>]",
    );
    process.exit(1);
  }

  const existingManifest =
    mergePath && fs.existsSync(mergePath) ? JSON.parse(fs.readFileSync(mergePath, "utf8")) : null;

  const manifest = buildWindowsUpdaterManifest({
    version,
    tag,
    repo,
    bundleDir,
    existingManifest,
  });

  fs.mkdirSync(path.dirname(output), { recursive: true });
  fs.writeFileSync(output, `${JSON.stringify(manifest, null, 2)}\n`, "utf8");
  console.log(`Wrote Windows updater manifest to ${output}`);
}

if (
  import.meta.url === `file://${process.argv[1]}` ||
  process.argv[1]?.endsWith("build-windows-updater-manifest.mjs")
) {
  main();
}
