import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { runInNewContext } from 'node:vm';

const html = readFileSync(new URL('../docs/index.html', import.meta.url), 'utf8');
const code = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].find(m => m[1].includes('goatcounter'))[1];
const site = 'https://aoe-234.github.io/cove/';
function visit(url, { frame, prerender, skip, blocked, webdriver } = {}) {
  const location = new URL(url);
  const hits = [];
  const window = { addEventListener() {} };
  window.top = frame ? {} : window;
  const localStorage = {
    getItem() { if (blocked) throw Error(); return skip },
    setItem(key, value) { assert.equal(key, 'skipgc'); skip = value },
    removeItem() { skip = null }
  };
  const link = href => ({ href, addEventListener(name, fn) { this[name] = fn } });
  const get = link(html.match(/<a\b[^>]*\bid="get"[^>]*\bhref="([^"]+)"/)[1]);
  const quick = link(html.match(/<a\b[^>]*\bid="quick"[^>]*\bhref="([^"]+)"/)[1]);
  const document = {
    visibilityState: 'visible', prerendering: prerender, referrer: 'https://example.org/private?secret',
    addEventListener() {}, removeEventListener() {}, createElement: () => ({}),
    head: { append(script) {
      assert.equal(script.src, 'count.js');
      const gc = window.goatcounter;
      assert.equal(gc.endpoint, 'https://aoe234.goatcounter.com/count');
      assert.ok(gc.no_onload && gc.no_events);
      gc.get_data = () => ({ s: 900, q: '?secret' });
      gc.count = args => hits.push(gc.get_data(args));
      script.onload();
    } }
  };
  runInNewContext(code, { window, document, location, get, quick, localStorage, URL, navigator: { webdriver },
    history: { replaceState() {} }, alert() {} });
  return { window, hits, get, quick, skip };
}

for (const url of ['file:///cove/', 'http://localhost/cove/', 'http://127.0.0.1/cove/',
                   'https://example.org/cove/', site + 'preview', site.replace('https:', 'http:')])
  assert.equal(visit(url).window.goatcounter, undefined);
for (const options of [{ frame: true }, { prerender: true }, { skip: 't' }, { blocked: true }, { webdriver: true }])
  assert.equal(visit(site, options).window.goatcounter, undefined);
const toggle = site + '#toggle-goatcounter';
assert.equal(visit(toggle).skip, 't');
assert.equal(visit(toggle).window.goatcounter, undefined);
assert.equal(visit(toggle, { skip: 't' }).skip, null);
const { hits, get, quick } = visit(site + '?secret');
assert.equal(quick.href, get.href);
// A non-DMG href must not count as a download event.
quick.href = '#download';
quick.click();
assert.equal(hits.length, 1);
assert.equal(hits[0].p, '/cove/');
assert.equal(hits[0].e, undefined);
get.click();
quick.href = get.href;
quick.click();
assert.equal(hits.length, 3);
for (const hit of hits.slice(1)) {
  assert.equal(hit.p, 'download-dmg-' + get.href.match(/Cove-(.+)-arm64/)[1]);
  assert.equal(hit.e, true);
}
for (const hit of hits) {
  assert.equal(hit.r, 'https://example.org');
  assert.deepEqual(Object.keys(hit).sort(), ['e', 'p', 'r']);
}
