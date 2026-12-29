// node --test desktop/cpp/tests/JsRegex.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { test } from 'node:test';

import {
  boostFlags,
  compileHarness,
  jsMatches,
  nativeMatches,
} from './jsRegexHarness.mjs';

const PATTERNS = [
  /https?:\/\/[^\s<>"'\u2018\u2019\u3000-\u3003\uFF01-\uFF0F]+/,
  /(?<![a-z\u0080-\u2017\u201A-\uFFFF_/-])[a-z\u0080-\u2017\u201A-\uFFFF_-]+\/[a-z.\u0080-\u2017]+/,
  /src(?=(?:\uC5D0\uC11C|\uC744)(?![\uAC00-\uD7A3]))/,
  /^한글$/,
  /[가-힣]+/,
  /[^가-힣]+/,
  /[\x20-\u00FF]+/,
  /\s\S+/,
  /[\S]+/,
  /[^\S]+/,
  /[\s\S]+/,
  /.+/,
  /.+/s,
  /é|\u00e8/,
  /[\w-]+/,
  /[\w.-]+@[\w.-]+/,
  /[+\-.]+/,
  /[[\]^]+/,
  /[a\]]+/,
  /<b>|\<i\>/,
  /\'q\'/,
  /\bword\b/i,
  /[A-F]+/i,
  /\t|\n|\x41/,
  /(?:a|b)*c{1,2}?/,
  /#\d+$/,
  /a.c/,
  /\uD83D\uDE00/,
];

const TEXTS = [
  '',
  'plain words only',
  'See https://example.com/a?b=c、then “http://x.y” and ‘z’.',
  'src/foo.ts에서 src을 고침, 경로/파일.md를 봄',
  '한글',
  '한글\n',
  'one\u00a0two\u3000three\u2028four\u2029five\r\nsix\ufeffseven\u0085eight',
  "a<i>b</i> <b>c</b> 'q' \"r\"",
  'Word WORD words word',
  'deadBEEF +1-2.3 [x] ^y]',
  'user.name@example.com, group/project#12',
  'emoji 😀 and 👩‍💻 a😀c abc a\u2028c',
  'éèÉ café',
  'tab\there A',
  'aababccc cc',
];

test('patterns match as they do in JavaScript', (t) => {
  const boost = boostFlags();
  if (!boost) {
    t.skip('Boost is not here. Build the GPUI app first, or install Boost.');
    return;
  }
  const workdir = fs.mkdtempSync(path.join(os.tmpdir(), 'js-regex-'));
  t.after(() => fs.rmSync(workdir, { recursive: true, force: true }));
  const binary = compileHarness(workdir, boost);

  const cases = PATTERNS.flatMap((regex) =>
    TEXTS.map((text) => [regex, text])
  );
  const native = nativeMatches(binary, cases);
  assert.equal(native.length, cases.length);
  cases.forEach((entry, index) => {
    assert.equal(
      native[index],
      jsMatches(entry),
      `${entry[0]} in ${JSON.stringify(entry[1])}`
    );
  });

  const unsupported = [/(a)\1/, /\p{L}/u, /(?<n>a)\k<n>/, /\cA/];
  assert.deepEqual(
    nativeMatches(
      binary,
      unsupported.map((regex) => [regex, 'aa'])
    ),
    unsupported.map(() => '!')
  );
});
