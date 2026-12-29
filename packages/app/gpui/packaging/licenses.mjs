// Writes the licences of everything that is compiled into the app: Rust crates, npm packages in the
// JavaScript bundle, and the C++ libraries of the native build. What the daemon uses is shipped as
// whole packages, each with its own licence file.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";

const LICENSE_FILE = /^(?:licen[cs]es?|copying|notice|unlicense)(?:[-_.].*)?$/i;

function licenseTexts(folder) {
  return readdirSync(folder, { withFileTypes: true })
    .filter((entry) => entry.isFile() && LICENSE_FILE.test(entry.name))
    .map((entry) => readFileSync(path.join(folder, entry.name), "utf8").trim());
}

/** Crates that end up in the binary: normal dependencies, not those of build scripts or tests. */
function crates(manifest, target) {
  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--format-version=1", "--manifest-path", manifest, "--filter-platform", target],
      { encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "inherit"] },
    ),
  );
  const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
  const reached = new Set();
  const visit = (id) => {
    if (reached.has(id)) return;
    reached.add(id);
    for (const { pkg, dep_kinds: kinds } of nodes.get(id).deps) {
      if (kinds.some(({ kind }) => kind === null)) visit(pkg);
    }
  };
  visit(metadata.resolve.root);
  return metadata.packages
    .filter(({ id }) => reached.has(id) && id !== metadata.resolve.root)
    .map(({ name, version, license, manifest_path: file }) => ({
      name: `${name} ${version}`,
      license,
      folder: path.dirname(file),
    }));
}

/** The npm packages that Metro put into the bundle, by the sources its map names. */
export function bundledPackageFolders(sources) {
  const folders = sources.map((source) => {
    const [folder] = /^.*\/node_modules\/(?:@[^/]+\/)?[^/]+/.exec(source) ?? [];
    return folder;
  });
  return [...new Set(folders.filter(Boolean))].sort();
}

function npmPackages(sourceMap, root) {
  const map = JSON.parse(readFileSync(sourceMap, "utf8"));
  const sources = map.sections
    ? map.sections.flatMap(({ map: part }) => part.sources)
    : map.sources;
  return bundledPackageFolders(sources).flatMap((folder) => {
    const manifest = path.resolve(root, folder, "package.json");
    if (!existsSync(manifest)) return [];
    const { name, version, license } = JSON.parse(readFileSync(manifest, "utf8"));
    return [{ name: `${name} ${version}`, license, folder: path.dirname(manifest) }];
  });
}

/** The folders of the C++ sources, `<cache>/sources/<name>-<hash>/<name>-<version>`. */
function nativeLibraries(nativeDeps) {
  const sources = path.join(nativeDeps, "sources");
  return readdirSync(sources).flatMap((entry) =>
    readdirSync(path.join(sources, entry), { withFileTypes: true })
      .filter((inner) => inner.isDirectory())
      .map((inner) => ({ name: inner.name, folder: path.join(sources, entry, inner.name) })),
  );
}

const SEPARATOR = `\n\n${"=".repeat(80)}\n\n`;
const INTRODUCTION =
  "Paseo contains the software below. The licences of V8 and ICU are in daemon/LICENSE, those of\n" +
  "the daemon's packages in their folders.";
const NO_TEXT = "These name their licence and come without its text:";

/** One section for each text, headed by everything that is under it. */
export function renderLicenses(components) {
  const byText = new Map();
  for (const { name, license, texts } of components) {
    const title = license ? `${name} (${license})` : name;
    for (const text of texts.length > 0 ? texts : [NO_TEXT]) {
      byText.set(text, [...(byText.get(text) ?? []), title]);
    }
  }
  const sections = [...byText].map(([text, titles]) => {
    const names = [...new Set(titles)].sort().join("\n");
    return text === NO_TEXT ? `${NO_TEXT}\n\n${names}` : `${names}\n\n${text}`;
  });
  return `${[INTRODUCTION, ...sections.sort()].join(SEPARATOR)}\n`;
}

export function collectLicenses({ manifest, target, sourceMap, sourceRoot, nativeDeps }) {
  const components = [
    ...crates(manifest, target),
    ...npmPackages(sourceMap, sourceRoot),
    ...(nativeDeps ? nativeLibraries(nativeDeps) : []),
  ];
  return renderLicenses(
    components.map(({ name, license, folder }) => ({ name, license, texts: licenseTexts(folder) })),
  );
}
