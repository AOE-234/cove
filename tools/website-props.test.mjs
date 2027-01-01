import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const docsDir = resolve(root, 'docs');
const html = readFileSync(resolve(docsDir, 'index.html'), 'utf8');

// 1. Every inline <script> block in docs/index.html must parse cleanly.
const scripts = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map(m => m[1]);
assert.ok(scripts.length >= 4, `expected at least 4 inline scripts, found ${scripts.length}`);
scripts.forEach((src, i) => {
  assert.doesNotThrow(() => new vm.Script(src, { filename: `docs/index.html#script-${i + 1}` }),
    `inline script ${i + 1} failed to parse`);
});

// 2. Unique IDs, valid internal #hash anchors, and valid aria-controls references.
const ids = new Set();
const dupIds = [];
for (const m of html.matchAll(/\bid="([^"]+)"/g)) {
  if (ids.has(m[1])) dupIds.push(m[1]);
  ids.add(m[1]);
}
assert.deepEqual(dupIds, [], `duplicate element IDs: ${dupIds.join(', ')}`);

const htmlNoScripts = html.replace(/<script>[\s\S]*?<\/script>/g, '');
const missingAnchors = [];
for (const m of htmlNoScripts.matchAll(/\bhref="#([^"]+)"/g)) {
  if (!ids.has(m[1])) missingAnchors.push(`#${m[1]}`);
}
for (const m of htmlNoScripts.matchAll(/\baria-controls="([^"]+)"/g)) {
  for (const id of m[1].trim().split(/\s+/)) {
    if (id && !ids.has(id)) missingAnchors.push(`aria-controls:${id}`);
  }
}
assert.deepEqual(missingAnchors, [], `dangling internal references: ${missingAnchors.join(', ')}`);

// 3. Every local file asset referenced in HTML/CSS exists under docs/.
const missingAssets = [];
const checkAsset = raw => {
  if (!raw || /^(?:https?:|mailto:|data:|#|javascript:)/i.test(raw)) return;
  const clean = raw.split(/[?#]/)[0];
  if (!clean) return;
  if (!existsSync(resolve(docsDir, clean))) missingAssets.push(clean);
};
for (const m of htmlNoScripts.matchAll(/\b(?:src|poster)="([^"]+)"/g)) checkAsset(m[1]);
for (const m of htmlNoScripts.matchAll(/url\(['"]?([^'")]+)['"]?\)/g)) checkAsset(m[1]);
assert.deepEqual(missingAssets, [], `missing local website assets: ${missingAssets.join(', ')}`);

// 4. Consistent release version across download links and install snippet.
const getHref = html.match(/<a\b[^>]*\bid="get"[^>]*\bhref="([^"]+)"/)?.[1];
const quickHref = html.match(/<a\b[^>]*\bid="quick"[^>]*\bhref="([^"]+)"/)?.[1];
assert.ok(getHref && quickHref, 'expected both #get and #quick download links');
assert.equal(quickHref, getHref, '#quick and #get hrefs must stay in sync');
const version = getHref.match(/Cove-([\d.]+)-arm64\.dmg$/)?.[1];
assert.ok(version, `could not parse version from ${getHref}`);
const dmgVersions = new Set([...html.matchAll(/Cove-([\d.]+)-arm64\.dmg/g)].map(m => m[1]));
assert.deepEqual([...dmgVersions], [version], `mismatched DMG versions in docs/index.html: ${[...dmgVersions].join(', ')}`);

// 5. Extract pure geometry & highlighter helpers directly from Script 3 via balanced-brace scanning
// and run bounded seeded property sweeps.
const mainScript = scripts.find(s => s.includes('function cut(stroke, a, b, reach)'));
assert.ok(mainScript, 'could not locate geometry script in docs/index.html');

function extractBalanced(src, prefix) {
  const start = src.indexOf(prefix);
  assert.notEqual(start, -1, `missing helper starting with: ${prefix}`);
  let i = src.indexOf('{', start);
  assert.notEqual(i, -1, `missing opening brace for: ${prefix}`);
  let depth = 0;
  for (; i < src.length; i++) {
    const ch = src[i];
    if (ch === '{') depth++;
    else if (ch === '}') {
      depth--;
      if (depth === 0) {
        const end = src[i + 1] === ';' ? i + 2 : i + 1;
        return src.slice(start, end);
      }
    }
  }
  assert.fail(`unbalanced braces while extracting: ${prefix}`);
}

function extractLine(src, prefix) {
  const start = src.indexOf(prefix);
  assert.notEqual(start, -1, `missing line starting with: ${prefix}`);
  const end = src.indexOf('\n', start);
  return src.slice(start, end === -1 ? src.length : end);
}

const geom = {};
vm.runInNewContext(
  [
    extractLine(mainScript, 'const clamp ='),
    extractBalanced(mainScript, 'const near ='),
    extractBalanced(mainScript, 'function cut(stroke, a, b, reach)'),
    extractLine(mainScript, 'const thin ='),
    extractLine(mainScript, 'const sideOf ='),
    extractBalanced(mainScript, 'function away(stroke, a, b)'),
    extractLine(mainScript, 'const SLACK ='),
    extractLine(mainScript, 'const level ='),
    'Object.assign(exports, { clamp, near, cut, thin, sideOf, away, SLACK, level });',
  ].join('\n'),
  { exports: geom, Math }
);

// Deterministic Mulberry32 PRNG + failure-only delta-debugging shrinker (0 overhead on passing runs).
function makeRng(seed) {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6D2B79F5) >>> 0;
    let t = Math.imul(s ^ (s >>> 15), 1 | s);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function shrinkArray(items, fails, minLen = 1) {
  let cur = items.slice();
  let step = Math.max(1, Math.floor(cur.length / 2));
  while (cur.length > minLen) {
    let shrank = false;
    for (let i = 0; i < cur.length; i += step) {
      const candidate = cur.slice(0, i).concat(cur.slice(i + step));
      if (candidate.length >= minLen && fails(candidate)) {
        cur = candidate;
        shrank = true;
        break;
      }
    }
    if (!shrank) {
      if (step === 1) break;
      step = Math.max(1, Math.floor(step / 2));
    }
  }
  return cur;
}

const rng = makeRng(0xC0FE2026);
const randRange = (lo, hi) => lo + rng() * (hi - lo);
const randPt = () => [randRange(0, 400), randRange(0, 400)];

// Property A: cut(stroke, a, b, reach) invariants across 1,000 random polylines & eraser sweeps.
for (let run = 0; run < 1000; run++) {
  const len = 1 + Math.floor(rng() * 14);
  const stroke = Array.from({ length: len }, randPt);
  const a = randPt();
  const b = rng() < 0.15 ? a.slice() : randPt();
  const reach = randRange(2, 40);

  const checkCut = s => {
    const pieces = geom.cut(s, a, b, reach);
    if (!Array.isArray(pieces)) return 'result is not an array';
    for (const piece of pieces) {
      if (!Array.isArray(piece) || piece.length < 1) return 'empty piece returned';
      for (const p of piece) {
        if (!Number.isFinite(p[0]) || !Number.isFinite(p[1])) return 'non-finite coordinate';
        if (geom.near(p, a, b) < reach - 1e-3) return `point left inside eraser reach (${geom.near(p, a, b)} < ${reach})`;
      }
    }
    return null;
  };

  const err = checkCut(stroke);
  if (err) {
    const minimal = shrinkArray(stroke, s => checkCut(s) !== null, 1);
    assert.fail(`cut() property failed on run ${run}: ${err}; minimal stroke=${JSON.stringify(minimal)}, a=${JSON.stringify(a)}, b=${JSON.stringify(b)}, reach=${reach}`);
  }

  // Far stroke must remain untouched.
  const far = stroke.map(([x, y]) => [x + 2000, y + 2000]);
  assert.deepEqual(structuredClone(geom.cut(far, a, b, reach)), [far], `far stroke mutated on run ${run}`);

  // Full bounding sweep must erase the stroke completely.
  assert.deepEqual(structuredClone(geom.cut(stroke, [200, 200], [200, 200], 1000)), [], `full-cover sweep left residue on run ${run}`);
}

// Property B: away(stroke, a, b) non-negative, finite, and zero on guaranteed crossing segments.
for (let run = 0; run < 1000; run++) {
  const len = 1 + Math.floor(rng() * 10);
  const stroke = Array.from({ length: len }, randPt);
  const a = randPt();
  const b = randPt();
  const d = geom.away(stroke, a, b);
  assert.ok(Number.isFinite(d) && d >= 0, `away() returned invalid distance ${d}`);
  if (len === 1) {
    assert.ok(Math.abs(d - geom.near(stroke[0], a, b)) < 1e-9, 'single-point away() must match near()');
  }
  // Construct two strictly crossing segments and verify away() === 0.
  const cx = randRange(50, 350), cy = randRange(50, 350), span = randRange(10, 60);
  assert.equal(geom.away([[cx - span, cy], [cx + span, cy]], [cx, cy - span], [cx, cy + span]), 0,
    'crossing segment must have zero away() distance');
}

// Property C: level(runs, free) highlighter straight-bar vs freehand law across 500 seeded runs.
for (let run = 0; run < 500; run++) {
  const pts = Array.from({ length: 1 + Math.floor(rng() * 12) }, randPt);
  const runs = [pts];
  assert.equal(geom.level(runs, true), runs, 'freehand mode must return runs unchanged');
  const straight = structuredClone(geom.level(runs, false));
  const xs = pts.map(p => p[0]);
  const minX = Math.min(...xs), maxX = Math.max(...xs);
  if (maxX > minX) {
    assert.equal(straight.length, 1);
    assert.deepEqual(straight[0], [[minX, pts[0][1]], [maxX, pts[0][1]]]);
  } else {
    assert.deepEqual(straight, [], 'zero-width straight highlight click must drop cleanly');
  }
}

// 6. Cove for iPad page, cross-links, license files, and visible-copy hygiene.
const ipadDir = resolve(docsDir, 'ipad');
const ipadHtml = readFileSync(resolve(ipadDir, 'index.html'), 'utf8');
const ipadCss = readFileSync(resolve(ipadDir, 'ipad.css'), 'utf8');
const ipadJs = readFileSync(resolve(ipadDir, 'ipad.js'), 'utf8');

assert.doesNotThrow(() => new vm.Script(ipadJs, { filename: 'docs/ipad/ipad.js' }), 'docs/ipad/ipad.js failed to parse');

// Unique IDs and valid internal references in docs/ipad/index.html.
const ipadIds = new Set();
const ipadDupIds = [];
for (const m of ipadHtml.matchAll(/\bid="([^"]+)"/g)) {
  if (ipadIds.has(m[1])) ipadDupIds.push(m[1]);
  ipadIds.add(m[1]);
}
assert.deepEqual(ipadDupIds, [], `duplicate IDs in docs/ipad/index.html: ${ipadDupIds.join(', ')}`);

const ipadNoScripts = ipadHtml.replace(/<script[\s\S]*?<\/script>/g, '');
const ipadMissingRefs = [];
for (const m of ipadNoScripts.matchAll(/\bhref="#([^"]+)"/g)) {
  if (!ipadIds.has(m[1])) ipadMissingRefs.push(`#${m[1]}`);
}
for (const m of ipadNoScripts.matchAll(/\baria-(?:controls|labelledby)="([^"]+)"/g)) {
  for (const id of m[1].trim().split(/\s+/)) {
    if (id && !ipadIds.has(id)) ipadMissingRefs.push(`aria:${id}`);
  }
}
assert.deepEqual(ipadMissingRefs, [], `dangling refs in docs/ipad/index.html: ${ipadMissingRefs.join(', ')}`);

// Every local asset and relative link in docs/ipad/ resolves on disk, and required license files stay bundled.
const ipadMissingAssets = [];
const checkIpadAsset = raw => {
  if (!raw || /^(?:https?:|mailto:|data:|#|javascript:)/i.test(raw)) return;
  const clean = raw.split(/[?#]/)[0];
  if (!clean) return;
  const target = resolve(ipadDir, clean);
  if (!existsSync(target) && !existsSync(resolve(target, 'index.html'))) ipadMissingAssets.push(clean);
};
for (const m of ipadNoScripts.matchAll(/\b(?:src|href)="([^"]+)"/g)) checkIpadAsset(m[1]);
for (const m of ipadCss.matchAll(/url\(['"]?([^'")]+)['"]?\)/g)) checkIpadAsset(m[1]);
for (const lic of ['OFL-Source-Serif.txt', 'OFL-Caveat.txt', 'Cove-LICENSE.txt']) {
  if (!existsSync(resolve(ipadDir, 'assets', lic))) ipadMissingAssets.push(`assets/${lic}`);
}
assert.deepEqual(ipadMissingAssets, [], `missing docs/ipad assets or licenses: ${ipadMissingAssets.join(', ')}`);

// Bidirectional relative links between /cove/ and /cove/ipad/ (must not use root-relative / links).
assert.match(htmlNoScripts, /<header\b[^>]*masthead[\s\S]*?<a\b[^>]*href="ipad\/"[^>]*>iPad<\/a>/, 'Mac header must link to ipad/');
assert.ok(ipadNoScripts.includes('href="../"'), 'iPad page must link back to ../');
assert.equal([...ipadNoScripts.matchAll(/\bhref="\/(?!\/)/g)].length, 0, 'iPad page must not use root-relative / hrefs');

// Visible copy checks across both pages: zero em dashes, zero "calm", and no Mac page-84/page-6 claim on iPad.
const visibleText = doc => doc
  .replace(/<!--[\s\S]*?-->/g, ' ')
  .replace(/<style[\s\S]*?<\/style>/gi, ' ')
  .replace(/<script[\s\S]*?<\/script>/gi, ' ')
  .replace(/<[^>]+>/g, ' ');
for (const [name, doc] of [['docs/index.html', html], ['docs/ipad/index.html', ipadHtml]]) {
  const txt = visibleText(doc);
  assert.ok(!/—|&mdash;|&#8212;|&#x2014;/i.test(txt), `${name} contains an em dash in visible copy`);
  assert.ok(!/\bcalm\b/i.test(txt), `${name} contains banned word "calm" in visible copy`);
}
assert.ok(!/\bpage\s*(?:84|6)\b/i.test(visibleText(ipadHtml)), 'docs/ipad/index.html must not carry the Mac page-84/page-6 example');
assert.match(visibleText(ipadHtml), /beta coming soon/i, 'docs/ipad/index.html must state iPad beta coming soon');
assert.ok(!/<input\b[^>]*type="email"/i.test(ipadHtml), 'docs/ipad/index.html must not invent an email signup form');

const sitemap = readFileSync(resolve(docsDir, 'sitemap.xml'), 'utf8');
assert.ok(sitemap.includes('https://aoe-234.github.io/cove/ipad/'), 'docs/sitemap.xml must include /cove/ipad/');

console.log(`website-props: ok (${scripts.length} Mac scripts + ipad.js parsed, ${ids.size}+${ipadIds.size} unique IDs, version ${version}, 2,500 property runs passed)`);
