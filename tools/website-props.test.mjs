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

// 6. Subpages (iPad, Privacy, Support), cross-links, license files, and visible-copy hygiene.
const ipadDir = resolve(docsDir, 'ipad');
const privacyDir = resolve(docsDir, 'privacy');
const supportDir = resolve(docsDir, 'support');
const ipadHtml = readFileSync(resolve(ipadDir, 'index.html'), 'utf8');
const ipadCss = readFileSync(resolve(ipadDir, 'ipad.css'), 'utf8');
const ipadJs = readFileSync(resolve(ipadDir, 'ipad.js'), 'utf8');
const infoCss = readFileSync(resolve(docsDir, 'info.css'), 'utf8');
const infoJs = readFileSync(resolve(docsDir, 'info.js'), 'utf8');
const privacyHtml = readFileSync(resolve(privacyDir, 'index.html'), 'utf8');
const supportHtml = readFileSync(resolve(supportDir, 'index.html'), 'utf8');

assert.doesNotThrow(() => new vm.Script(ipadJs, { filename: 'docs/ipad/ipad.js' }), 'docs/ipad/ipad.js failed to parse');
assert.doesNotThrow(() => new vm.Script(infoJs, { filename: 'docs/info.js' }), 'docs/info.js failed to parse');

const visibleText = doc => doc
  .replace(/<!--[\s\S]*?-->/g, ' ')
  .replace(/<style[\s\S]*?<\/style>/gi, ' ')
  .replace(/<script[\s\S]*?<\/script>/gi, ' ')
  .replace(/<[^>]+>/g, ' ');

let subpageIdTotal = 0;
function checkSubpage(name, baseDir, docHtml, cssPairs = []) {
  const pageIds = new Set();
  const dups = [];
  for (const m of docHtml.matchAll(/\bid="([^"]+)"/g)) {
    if (pageIds.has(m[1])) dups.push(m[1]);
    pageIds.add(m[1]);
  }
  assert.deepEqual(dups, [], `duplicate IDs in ${name}: ${dups.join(', ')}`);
  subpageIdTotal += pageIds.size;

  const stripped = docHtml.replace(/<script[\s\S]*?<\/script>/g, '');
  const missingRefs = [];
  for (const m of stripped.matchAll(/\bhref="#([^"]+)"/g)) {
    if (!pageIds.has(m[1])) missingRefs.push(`#${m[1]}`);
  }
  for (const m of stripped.matchAll(/\baria-(?:controls|labelledby)="([^"]+)"/g)) {
    for (const id of m[1].trim().split(/\s+/)) {
      if (id && !pageIds.has(id)) missingRefs.push(`aria:${id}`);
    }
  }
  assert.deepEqual(missingRefs, [], `dangling refs in ${name}: ${missingRefs.join(', ')}`);

  const missingAssets = [];
  const checkAssetIn = (dir, raw) => {
    if (!raw || /^(?:https?:|mailto:|data:|#|javascript:)/i.test(raw)) return;
    const clean = raw.split(/[?#]/)[0];
    if (!clean) return;
    const target = resolve(dir, clean);
    if (!existsSync(target) && !existsSync(resolve(target, 'index.html'))) missingAssets.push(clean);
  };
  for (const m of stripped.matchAll(/\b(?:src|href)="([^"]+)"/g)) checkAssetIn(baseDir, m[1]);
  for (const [cssDir, cssText] of cssPairs) {
    for (const m of cssText.matchAll(/url\(['"]?([^'")]+)['"]?\)/g)) checkAssetIn(cssDir, m[1]);
  }
  assert.deepEqual(missingAssets, [], `missing local assets in ${name}: ${missingAssets.join(', ')}`);
  assert.equal([...stripped.matchAll(/\bhref="\/(?!\/)/g)].length, 0, `${name} must not use root-relative / hrefs`);
  assert.ok(stripped.includes('href="../"'), `${name} must link back to ../`);

  const txt = visibleText(docHtml);
  assert.ok(!/—|&mdash;|&#8212;|&#x2014;/i.test(txt), `${name} contains an em dash in visible copy`);
  assert.ok(!/\bcalm\b/i.test(txt), `${name} contains banned word "calm" in visible copy`);
}

checkSubpage('docs/ipad/index.html', ipadDir, ipadHtml, [[ipadDir, ipadCss]]);
checkSubpage('docs/privacy/index.html', privacyDir, privacyHtml, [[docsDir, infoCss]]);
checkSubpage('docs/support/index.html', supportDir, supportHtml, [[docsDir, infoCss]]);

for (const lic of ['OFL-Source-Serif.txt', 'OFL-Caveat.txt', 'Cove-LICENSE.txt']) {
  assert.ok(existsSync(resolve(ipadDir, 'assets', lic)), `missing license file docs/ipad/assets/${lic}`);
}

// Bidirectional relative links across Mac, iPad, Privacy, and Support.
assert.match(htmlNoScripts, /<header\b[^>]*masthead[\s\S]*?<a\b[^>]*href="ipad\/"[^>]*>iPad<\/a>/, 'Mac header must link to ipad/');
assert.match(htmlNoScripts, /<footer[\s\S]*?href="support\/"[\s\S]*?href="privacy\/"/, 'Mac footer must link to support/ and privacy/');
assert.match(ipadHtml, /<footer[\s\S]*?href="\.\.\/support\/"[\s\S]*?href="\.\.\/privacy\/"/, 'iPad footer must link to ../support/ and ../privacy/');

// Visible copy hygiene on Mac homepage too + iPad, Privacy, and Support invariants.
const macTxt = visibleText(html);
assert.ok(!/—|&mdash;|&#8212;|&#x2014;/i.test(macTxt), 'docs/index.html contains an em dash in visible copy');
assert.ok(!/\bcalm\b/i.test(macTxt), 'docs/index.html contains banned word "calm" in visible copy');
assert.ok(!/\bpage\s*(?:84|6)\b/i.test(visibleText(ipadHtml)), 'docs/ipad/index.html must not carry the Mac page-84/page-6 example');
assert.match(visibleText(ipadHtml), /beta coming soon/i, 'docs/ipad/index.html must state iPad beta coming soon');
assert.ok(!/<input\b[^>]*type="email"/i.test(ipadHtml), 'docs/ipad/index.html must not invent an email signup form');
assert.ok(existsSync(resolve(ipadDir, 'assets', 'social.jpg')), 'missing docs/ipad/assets/social.jpg');

const privacyTxt = visibleText(privacyHtml);
assert.match(privacyTxt, /Data Not Collected/i, 'Privacy policy must declare Data Not Collected');
assert.match(privacyTxt, /download updates in the background/i, 'Privacy policy must disclose Mac background update downloads');
assert.match(privacyTxt, /Assistant’s settings can contact/i, 'Privacy policy must disclose Mac Assistant settings network contact');
assert.match(privacyTxt, /in-app Safari/i, 'Privacy policy must describe in-app Safari link opening');
assert.match(privacyTxt, /aoe234\.goatcounter\.com/i, 'Privacy policy must name GoatCounter.com recipient');
assert.match(privacyTxt, /Keeping and deleting data/i, 'Privacy policy must include retention and deletion section');
assert.match(privacyTxt, /TestFlight/i, 'Privacy policy must disclose TestFlight beta diagnostics');
assert.match(privacyTxt, /iCloud Backup/i, 'Privacy policy must qualify iPadOS device backups');

const supportTxt = visibleText(supportHtml);
assert.match(supportTxt, /Back up library/i, 'Support page must name Back up library');
assert.match(supportTxt, /Restore from a backup/i, 'Support page must name Restore from a backup');
assert.match(supportTxt, /Save to Files/i, 'Support page must mention Save to Files');
assert.match(supportTxt, /Export PDF folders/i, 'Support page must mention Export PDF folders');
assert.match(supportTxt, /Recover a note/i, 'Support page must mention Recover a note');
assert.match(supportTxt, /\.covelibrary/i, 'Support page must cover .covelibrary backup/restore');

assert.ok(html.includes("addEventListener('storage'"), 'Mac homepage must listen to cross-tab storage theme updates');

const sitemap = readFileSync(resolve(docsDir, 'sitemap.xml'), 'utf8');
for (const loc of ['/cove/', '/cove/ipad/', '/cove/support/', '/cove/privacy/']) {
  assert.ok(sitemap.includes(`https://aoe-234.github.io${loc}`), `docs/sitemap.xml must include ${loc}`);
}

console.log(`website-props: ok (${scripts.length} Mac scripts + ipad.js + info.js parsed, ${ids.size}+${subpageIdTotal} unique IDs, version ${version}, 2,500 property runs passed)`);
