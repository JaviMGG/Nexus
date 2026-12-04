#!/usr/bin/env node
// Genera el manifiesto latest.json que consume el actualizador de NEXUS.
// Uso: node scripts/make-latest-json.mjs <dir-artefactos> <versión> <tag> <owner/repo> [salida]
// Exige un artefacto firmado (.sig) para cada plataforma; si falta alguna, falla.
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [dir, version, tag, repo, outArg] = process.argv.slice(2);
if (!dir || !version || !tag || !repo) {
  console.error("Uso: node scripts/make-latest-json.mjs <dir> <versión> <tag> <owner/repo> [salida]");
  process.exit(1);
}
if (tag !== `v${version}`) {
  console.error(`El tag ${tag} no coincide con la versión ${version}`);
  process.exit(1);
}
const out = outArg ?? join(dir, "latest.json");

// Artefactos de actualización por plataforma, en orden de preferencia (ver docs/RELEASE.md).
const RULES = [
  { re: /\.AppImage\.tar\.gz$/, platform: "linux-x86_64" },
  { re: /\.AppImage$/, platform: "linux-x86_64" },
  { re: /\.nsis\.zip$/, platform: "windows-x86_64" },
  { re: /-setup\.exe$/, platform: "windows-x86_64" },
  { re: /_aarch64\.app\.tar\.gz$/, platform: "darwin-aarch64" },
  { re: /_x64\.app\.tar\.gz$/, platform: "darwin-x86_64" },
];
const REQUIRED = [...new Set(RULES.map((r) => r.platform))];

const files = readdirSync(dir).sort();
const platforms = {};
for (const rule of RULES) {
  if (platforms[rule.platform]) continue;
  const file = files.find((f) => rule.re.test(f));
  if (!file) continue;
  const sigPath = join(dir, `${file}.sig`);
  if (!existsSync(sigPath)) throw new Error(`Falta la firma ${file}.sig`);
  platforms[rule.platform] = {
    file,
    signature: readFileSync(sigPath, "utf8").trim(),
    url: `https://github.com/${repo}/releases/download/${tag}/${encodeURIComponent(file)}`,
  };
}

const missing = REQUIRED.filter((p) => !platforms[p]);
if (missing.length) throw new Error(`Faltan artefactos de actualización para: ${missing.join(", ")}`);

const manifest = {
  version,
  notes: `NEXUS ${version}`,
  pub_date: new Date().toISOString(),
  platforms: Object.fromEntries(
    REQUIRED.map((p) => [p, { signature: platforms[p].signature, url: platforms[p].url }]),
  ),
};
writeFileSync(out, JSON.stringify(manifest, null, 2) + "\n");
console.log(`latest.json escrito en ${out} (${REQUIRED.length} plataformas)`);
