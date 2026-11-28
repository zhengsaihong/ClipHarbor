import { mkdir, readFile, writeFile } from "node:fs/promises";

const cliManifest = new URL("../node_modules/@tauri-apps/cli/package.json", import.meta.url);
const { version } = JSON.parse(await readFile(cliManifest, "utf8"));
const templateUrl = new URL(
  "https://api.github.com/repos/tauri-apps/tauri/contents/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi",
);
templateUrl.searchParams.set("ref", `tauri-cli-v${version}`);

const response = await fetch(templateUrl, {
  headers: { Accept: "application/vnd.github+json" },
  signal: AbortSignal.timeout(30_000),
});
if (!response.ok) {
  throw new Error(`Could not fetch the NSIS template for Tauri CLI ${version}: HTTP ${response.status}`);
}

const { content } = await response.json();
const template = Buffer.from(content, "base64").toString("utf8");
const compressorLine = '  SetCompressor /SOLID "{{compression}}"';
if (!template.includes(compressorLine)) {
  throw new Error(`The NSIS compression directive changed in Tauri CLI ${version}`);
}

// The dictionary needs to span both FFmpeg binaries to reuse their shared code.
const installer = template.replace(compressorLine, `${compressorLine}\n  SetCompressorDictSize 128`);
const outputDirectory = new URL("../src-tauri/gen/", import.meta.url);
await mkdir(outputDirectory, { recursive: true });
await writeFile(new URL("installer.nsi", outputDirectory), installer);
