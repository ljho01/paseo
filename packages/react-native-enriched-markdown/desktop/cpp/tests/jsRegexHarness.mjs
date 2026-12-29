import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));

const BUILD_SOURCES = path.resolve(
  here,
  '../../../../../.artifacts/gpui/macos/native-deps/sources'
);

/** Compiler flags for Boost: the system's, or what the GPUI build unpacked. */
export function boostFlags() {
  if (fs.existsSync('/usr/include/boost/regex.hpp')) return [];
  if (!fs.existsSync(BUILD_SOURCES)) return null;
  for (const source of fs.readdirSync(BUILD_SOURCES)) {
    if (!source.startsWith('boost-')) continue;
    for (const version of fs.readdirSync(path.join(BUILD_SOURCES, source))) {
      const root = path.join(BUILD_SOURCES, source, version);
      if (fs.existsSync(path.join(root, 'boost/regex.hpp'))) {
        return ['-isystem', root];
      }
    }
  }
  return null;
}

export function compileHarness(workdir, boost) {
  const binary = path.join(workdir, 'js-regex-test');
  execFileSync(process.env.CXX ?? 'c++', [
    '-std=c++20',
    '-O1',
    '-Wall',
    '-Werror',
    ...boost,
    path.join(here, 'JsRegexTest.cpp'),
    '-o',
    binary,
  ]);
  return binary;
}

/** One line for each `[RegExp, string]`, as JsRegexTest.cpp prints it. */
export function nativeMatches(binary, cases) {
  const input = Buffer.concat(
    cases.flatMap(([regex, text]) => {
      const source = Buffer.from(regex.source);
      const bytes = Buffer.from(text);
      const flags = `-${regex.ignoreCase ? 'i' : ''}${regex.dotAll ? 's' : ''}`;
      return [
        Buffer.from(`${flags} ${source.length} ${bytes.length}\n`),
        source,
        bytes,
      ];
    })
  );
  return execFileSync(binary, { input, maxBuffer: 1 << 30 })
    .toString()
    .trimEnd()
    .split('\n');
}

export function jsMatches([regex, text]) {
  const flags = `${regex.ignoreCase ? 'i' : ''}${regex.dotAll ? 's' : ''}`;
  const found = [...text.matchAll(new RegExp(regex.source, `g${flags}`))]
    .filter((match) => match[0].length > 0)
    .map((match) => `${match.index},${match.index + match[0].length}`);
  const any = new RegExp(regex.source, flags).test(text);
  return [any ? '1' : '0', ...found].join(' ');
}
