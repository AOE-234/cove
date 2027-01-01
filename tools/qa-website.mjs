import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import http from 'node:http';
import { tmpdir } from 'node:os';
import { dirname, extname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const docsDir = resolve(root, 'docs');

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.webp': 'image/webp',
  '.mp4': 'video/mp4',
  '.vtt': 'text/vtt; charset=utf-8',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.json': 'application/json; charset=utf-8',
  '.txt': 'text/plain; charset=utf-8',
  '.xml': 'application/xml; charset=utf-8',
};

function startServer() {
  return new Promise((resolveServer, rejectServer) => {
    const server = http.createServer((req, res) => {
      const reqPath = (req.url || '/').split(/[?#]/)[0];
      // Mirror GitHub Pages project prefix (/cove/) and directory trailing-slash redirects.
      if (['/cove', '/cove/ipad', '/cove/privacy', '/cove/support'].includes(reqPath)) {
        res.writeHead(301, { Location: reqPath + '/' }).end();
        return;
      }
      const stripped = reqPath.startsWith('/cove/') ? reqPath.slice('/cove/'.length) : reqPath.replace(/^\/+/, '');
      const rel = stripped === '' ? 'index.html' : stripped;
      const full = resolve(docsDir, rel);
      if (!full.startsWith(docsDir)) {
        res.writeHead(403).end('forbidden');
        return;
      }
      try {
        const st = statSync(full);
        if (st.isDirectory() && !reqPath.endsWith('/')) {
          res.writeHead(301, { Location: reqPath + '/' }).end();
          return;
        }
        const target = st.isDirectory() ? join(full, 'index.html') : full;
        const data = readFileSync(target);
        const type = MIME[extname(target).toLowerCase()] || 'application/octet-stream';
        res.writeHead(200, { 'Content-Type': type, 'Content-Length': data.length });
        res.end(data);
      } catch {
        res.writeHead(404).end('not found');
      }
    });
    server.once('error', rejectServer);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolveServer({ server, url: `http://127.0.0.1:${addr.port}/cove/` });
    });
  });
}

function findChrome() {
  const candidates = [
    process.env.CHROME_BIN,
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/usr/bin/google-chrome',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
  ].filter(Boolean);
  for (const bin of candidates) {
    try {
      statSync(bin);
      return bin;
    } catch {}
  }
  throw new Error('Chrome/Chromium binary not found; set CHROME_BIN to run qa-website.mjs');
}

async function launchChrome() {
  const bin = findChrome();
  const profile = mkdtempSync(join(tmpdir(), 'cove-site-qa-'));
  const proc = spawn(bin, [
    '--headless=new',
    '--disable-gpu',
    '--no-first-run',
    '--no-default-browser-check',
    '--mute-audio',
    '--remote-debugging-port=0',
    `--user-data-dir=${profile}`,
    'about:blank',
  ], { stdio: ['ignore', 'ignore', 'pipe'] });

  const wsUrl = await new Promise((res, rej) => {
    let stderr = '';
    const timer = setTimeout(() => rej(new Error(`Chrome startup timed out.\n${stderr}`)), 15000);
    proc.stderr.on('data', chunk => {
      stderr += chunk.toString();
      const match = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
      if (match) {
        clearTimeout(timer);
        res(match[1]);
      }
    });
    proc.once('exit', code => {
      clearTimeout(timer);
      rej(new Error(`Chrome exited early (${code}).\n${stderr}`));
    });
  });

  const cleanup = async () => {
    if (proc.exitCode === null) {
      const exited = new Promise(res => proc.once('exit', res));
      try { proc.kill('SIGTERM'); } catch {}
      await Promise.race([exited, new Promise(res => setTimeout(res, 2000))]);
      if (proc.exitCode === null) {
        try { proc.kill('SIGKILL'); } catch {}
        await Promise.race([exited, new Promise(res => setTimeout(res, 1000))]);
      }
    }
    try { rmSync(profile, { recursive: true, force: true }); } catch {}
  };
  return { proc, wsUrl, cleanup };
}

class CDP {
  constructor(ws) {
    this.ws = ws;
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Map();
    ws.addEventListener('message', ev => {
      const msg = JSON.parse(ev.data.toString());
      if (msg.id) {
        const entry = this.pending.get(msg.id);
        if (!entry) return;
        this.pending.delete(msg.id);
        if (msg.error) entry.rej(new Error(`${entry.method}: ${msg.error.message}`));
        else entry.res(msg.result);
      } else if (msg.method) {
        for (const fn of this.listeners.get(msg.method) || []) fn(msg.params);
      }
    });
  }
  send(method, params = {}, sessionId) {
    const id = this.nextId++;
    const payload = sessionId ? { id, method, params, sessionId } : { id, method, params };
    return new Promise((res, rej) => {
      this.pending.set(id, { res, rej, method });
      this.ws.send(JSON.stringify(payload));
    });
  }
  on(method, fn) {
    if (!this.listeners.has(method)) this.listeners.set(method, []);
    this.listeners.get(method).push(fn);
    return () => {
      const list = this.listeners.get(method);
      if (!list) return;
      const idx = list.indexOf(fn);
      if (idx !== -1) list.splice(idx, 1);
    };
  }
  once(method, fn) {
    const off = this.on(method, params => {
      off();
      fn(params);
    });
    return off;
  }
}

async function openTarget(cdp, url, width, height) {
  const { targetId } = await cdp.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await cdp.send('Target.attachToTarget', { targetId, flatten: true });
  const send = (m, p = {}) => cdp.send(m, p, sessionId);
  const errors = [];
  const failedUrls = [];

  const offs = [
    cdp.on('Runtime.exceptionThrown', p => {
      if (p.sessionId && p.sessionId !== sessionId) return;
      errors.push(`exception: ${p.exceptionDetails?.text || 'unknown'}`);
    }),
    cdp.on('Runtime.consoleAPICalled', p => {
      if (p.type === 'error') errors.push(`console.error: ${p.args?.map(a => a.value || a.description).join(' ')}`);
    }),
    cdp.on('Network.responseReceived', p => {
      if (p.response?.url?.startsWith('http://127.0.0.1') && p.response.status >= 400) {
        failedUrls.push(`${p.response.status} ${p.response.url}`);
      }
    }),
  ];

  await send('Page.enable');
  await send('Runtime.enable');
  await send('Network.enable');
  await send('Emulation.setDeviceMetricsOverride', {
    width, height, deviceScaleFactor: 2, mobile: width < 500,
  });

  const loaded = new Promise(res => cdp.once('Page.loadEventFired', res));
  await send('Page.navigate', { url });
  await Promise.race([loaded, new Promise((_, rej) => setTimeout(() => rej(new Error('page load timeout')), 15000))]);

  const evalJs = async expr => {
    const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw new Error(`JS error: ${r.exceptionDetails.text}`);
    return r.result?.value;
  };
  const close = () => {
    for (const off of offs) off();
    return cdp.send('Target.closeTarget', { targetId });
  };
  return { evalJs, send, errors, failedUrls, close };
}

async function main() {
  const { server, url } = await startServer();
  const chrome = await launchChrome();
  let ws;
  try {
    ws = new WebSocket(chrome.wsUrl);
    await new Promise((res, rej) => {
      ws.addEventListener('open', res, { once: true });
      ws.addEventListener('error', rej, { once: true });
    });
    const cdp = new CDP(ws);

    const ipadUrl = new URL('ipad/', url).href;
    const privacyUrl = new URL('privacy/', url).href;
    const supportUrl = new URL('support/', url).href;
    const navCheckExpr = `(sel) => {
      const els = [...document.querySelectorAll(sel)].filter(el => {
        const s = getComputedStyle(el);
        return !el.hidden && s.display !== 'none' && el.getBoundingClientRect().width > 0;
      });
      const rects = els.map(el => ({ text: el.textContent.trim() || el.getAttribute('aria-label') || el.tagName, r: el.getBoundingClientRect() }));
      const overlaps = [];
      for (let i = 0; i < rects.length; i++) {
        for (let j = i + 1; j < rects.length; j++) {
          const a = rects[i].r, b = rects[j].r;
          if (a.left < b.right - 1 && a.right > b.left + 1 && a.top < b.bottom - 1 && a.bottom > b.top + 1) {
            overlaps.push(rects[i].text + ' <-> ' + rects[j].text);
          }
        }
      }
      const ys = rects.map(x => x.r.top + x.r.height / 2);
      const rowSpread = ys.length ? Math.max(...ys) - Math.min(...ys) : 0;
      const brandIcons = [...document.querySelectorAll('header .brand img')].filter(img => getComputedStyle(img).display !== 'none' && img.getBoundingClientRect().width > 0).length;
      return { overlaps, rowSpread, brandIcons };
    }`;

    // 1. Check Mac homepage (/cove/) across desktop, tablet & mobile viewports.
    for (const [w, h] of [[1440, 900], [1280, 717], [1024, 768], [768, 1024], [390, 844], [320, 568]]) {
      const page = await openTarget(cdp, url, w, h);
      try {
        const res = await page.evalJs(`(() => {
          const overflow = document.documentElement.scrollWidth - document.documentElement.clientWidth;
          const videos = [...document.querySelectorAll('#recordings video')].map(v => ({
            src: v.querySelector('source')?.getAttribute('src') || v.getAttribute('src'),
            poster: v.getAttribute('poster'),
            tracks: v.querySelectorAll('track').length,
          }));
          const strip = document.querySelector('#strip');
          const markupHidden = !strip || strip.hidden || strip.classList.contains('away') || getComputedStyle(strip).display === 'none' || strip.getBoundingClientRect().height === 0;
          const ipadLink = document.querySelector('.masthead a[href="ipad/"]');
          const ipadRect = ipadLink ? ipadLink.getBoundingClientRect() : null;
          const nav = (${navCheckExpr})('.masthead nav > a, .masthead nav > button');
          const getHref = document.querySelector('#get')?.getAttribute('href');
          const quickHref = document.querySelector('#quick')?.getAttribute('href');
          return { overflow, videos, markupHidden, ipadOk: !!ipadRect && ipadRect.width > 0 && ipadRect.height >= 44, nav, getHref, quickHref };
        })()`);
        assert.ok(res.overflow <= 1, `Mac horizontal overflow ${res.overflow}px at ${w}x${h}`);
        assert.equal(res.videos.length, 3, `expected 3 showcase videos at ${w}x${h}`);
        for (const v of res.videos) assert.ok(v.src && v.poster && v.tracks >= 1, `incomplete video card: ${JSON.stringify(v)}`);
        if (w >= 1280) assert.equal(res.markupHidden, true, `Markup strip should start closed on desktop (${w}px)`);
        assert.equal(res.ipadOk, true, `header iPad link missing or undersized at ${w}x${h}`);
        assert.deepEqual(res.nav.overlaps, [], `Mac header nav overlap at ${w}x${h}: ${res.nav.overlaps.join(', ')}`);
        assert.ok(res.nav.rowSpread <= 8, `Mac header nav wrapped at ${w}x${h} (spread ${res.nav.rowSpread}px)`);
        assert.equal(res.nav.brandIcons, 1, `Mac header should show 1 brand icon at ${w}x${h}, saw ${res.nav.brandIcons}`);
        assert.equal(res.getHref, res.quickHref, `Mac #get/#quick mismatch at ${w}x${h}`);
        assert.match(res.getHref || '', /\/Cove-[\d.]+-arm64\.dmg$/, `unexpected Mac download href: ${res.getHref}`);
        assert.deepEqual(page.errors, [], `JS errors at ${w}x${h}: ${page.errors.join('; ')}`);
        assert.deepEqual(page.failedUrls, [], `failed local requests at ${w}x${h}: ${page.failedUrls.join('; ')}`);
      } finally {
        await page.close();
      }
    }

    // 2. Check iPad teaser page (/cove/ipad/) across desktop, tablet & mobile viewports, both themes, and Reduce Motion.
    for (const [w, h] of [[1440, 900], [1024, 768], [768, 1024], [390, 844], [320, 568]]) {
      const page = await openTarget(cdp, ipadUrl, w, h);
      try {
        const res = await page.evalJs(`(() => {
          const overflow = document.documentElement.scrollWidth - document.documentElement.clientWidth;
          const nb = document.querySelector('#notebook');
          const tb = document.querySelector('#toolbar');
          const nav = (${navCheckExpr})('header nav > a, header nav > button');
          const macLinks = [...document.querySelectorAll('a[href="../"]')].length;
          return {
            overflow,
            notebookLoaded: !!nb && nb.complete && nb.naturalWidth > 0,
            toolbarLoaded: !!tb && tb.complete && tb.naturalWidth > 0,
            nav,
            macLinks,
          };
        })()`);
        assert.ok(res.overflow <= 1, `iPad horizontal overflow ${res.overflow}px at ${w}x${h}`);
        assert.equal(res.notebookLoaded, true, `iPad notebook.png failed to load at ${w}x${h}`);
        assert.equal(res.toolbarLoaded, true, `iPad toolbar.png failed to load at ${w}x${h}`);
        assert.deepEqual(res.nav.overlaps, [], `iPad header nav overlap at ${w}x${h}: ${res.nav.overlaps.join(', ')}`);
        assert.ok(res.nav.rowSpread <= 8, `iPad header nav wrapped at ${w}x${h} (spread ${res.nav.rowSpread}px)`);
        assert.equal(res.nav.brandIcons, 1, `iPad header should show 1 brand icon at ${w}x${h}, saw ${res.nav.brandIcons}`);
        assert.ok(res.macLinks >= 3, `expected >= 3 links back to Mac homepage, got ${res.macLinks}`);
        assert.deepEqual(page.errors, [], `iPad JS errors at ${w}x${h}: ${page.errors.join('; ')}`);
        assert.deepEqual(page.failedUrls, [], `iPad failed local requests at ${w}x${h}: ${page.failedUrls.join('; ')}`);
      } finally {
        await page.close();
      }
    }

    // 3. Interactive checks on Mac (/cove/): menus, H shortcut, dark mode, download card, and navigation to /cove/ipad/ preserving theme.
    const page = await openTarget(cdp, url, 1440, 900);
    try {
      const check = await page.evalJs(`(async () => {
        const wait = ms => new Promise(r => setTimeout(r, ms));
        const toggleCheck = async (btnSel, menuSel) => {
          const btn = document.querySelector(btnSel);
          const menu = document.querySelector(menuSel);
          if (!btn || !menu) return { ok: false, reason: 'missing ' + btnSel + ' or ' + menuSel };
          btn.click(); await wait(30);
          const opened = !menu.hidden;
          btn.click(); await wait(30);
          const closed = menu.hidden;
          return { ok: opened && closed, opened, closed };
        };

        const titleToggle = await toggleCheck('#title', '#folder-menu');
        const moreToggle = await toggleCheck('#window [data-do="more"]', '#more-menu');

        // Keyboard 'H' opens the closed Markup strip on desktop.
        const strip = document.querySelector('#strip');
        const isClosed = el => !el || el.hidden || el.classList.contains('away') || getComputedStyle(el).display === 'none' || el.getBoundingClientRect().height === 0;
        const closedBeforeH = isClosed(strip);
        const winEl = document.querySelector('#window');
        winEl.dispatchEvent(new PointerEvent('pointerenter', { bubbles: true, pointerType: 'mouse' }));
        winEl.dispatchEvent(new KeyboardEvent('keydown', { key: 'h', bubbles: true }));
        await wait(30);
        const openAfterH = !isClosed(strip);

        // Dark mode toggle via #look changes theme cleanly without overflow.
        const look = document.querySelector('#look');
        const themeBefore = document.documentElement.dataset.theme || '';
        if (look) { look.click(); await wait(30); }
        const themeAfter = document.documentElement.dataset.theme || '';
        const darkOverflow = document.documentElement.scrollWidth - document.documentElement.clientWidth;

        // Clicking #get (with navigation prevented) reveals the inline #while card.
        const getBtn = document.querySelector('#get');
        const whileCard = document.querySelector('#while');
        getBtn.addEventListener('click', e => e.preventDefault(), { once: true });
        getBtn.click(); await wait(30);
        const whileShown = whileCard ? !whileCard.hidden : false;

        return { titleToggle, moreToggle, closedBeforeH, openAfterH, themeBefore, themeAfter, themeChanged: themeBefore !== themeAfter, darkOverflow, whileShown };
      })()`);

      assert.equal(check.titleToggle.ok, true, `#title menu toggle failed: ${JSON.stringify(check.titleToggle)}`);
      assert.equal(check.moreToggle.ok, true, `#more-menu toggle failed: ${JSON.stringify(check.moreToggle)}`);
      assert.equal(check.closedBeforeH, true, 'Markup strip should start closed before H shortcut');
      assert.equal(check.openAfterH, true, 'H shortcut should open Markup strip');
      assert.equal(check.themeChanged, true, '#look button did not toggle theme');
      assert.ok(check.darkOverflow <= 1, `dark mode horizontal overflow: ${check.darkOverflow}px`);
      assert.equal(check.whileShown, true, '#while download card did not appear on #get click');

      // Follow header "iPad" link -> verify /cove/ipad/ loads with exact same theme!
      const navToIpad = new Promise(res => cdp.once('Page.loadEventFired', res));
      await page.evalJs(`document.querySelector('.masthead a[href="ipad/"]').click()`);
      await Promise.race([navToIpad, new Promise((_, rej) => setTimeout(() => rej(new Error('iPad nav timeout')), 10000))]);

      const onIpad = await page.evalJs(`(() => ({
        pathname: location.pathname,
        theme: document.documentElement.dataset.theme,
        overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
      }))()`);
      assert.equal(onIpad.pathname, '/cove/ipad/', `expected /cove/ipad/, got ${onIpad.pathname}`);
      assert.equal(onIpad.theme, check.themeAfter, `theme did not persist Mac -> iPad (${check.themeAfter} vs ${onIpad.theme})`);
      assert.ok(onIpad.overflow <= 1, `iPad dark overflow: ${onIpad.overflow}px`);

      // Test iPad controls: Illustrative notes toggle, gallery modal, ArrowRight/ArrowLeft, #next/#prev, Escape, Reduce Motion.
      const ipadControls = await page.evalJs(`(async () => {
        const wait = ms => new Promise(r => setTimeout(r, ms));
        const ink = document.querySelector('#ink');
        const notes = document.querySelector('.notes');
        const initialChecked = ink.checked;
        ink.click(); await wait(30);
        const hiddenAfterOff = notes.classList.contains('off') && !ink.checked;
        ink.click(); await wait(30);
        const shownAfterOn = !notes.classList.contains('off') && ink.checked;

        // Open screenshot gallery from hero button
        const gallery = document.querySelector('#gallery');
        document.querySelector('.actions [data-shot="0"]').click(); await wait(30);
        const open0 = gallery.open;
        const shot0Title = document.querySelector('#shot-title').textContent;
        const shot0Full = document.querySelector('#full').getAttribute('href');
        const shot0Src = gallery.querySelector('.original').getAttribute('src');

        // ArrowRight -> toolbar screenshot
        gallery.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true })); await wait(30);
        const shot1Title = document.querySelector('#shot-title').textContent;
        const shot1Full = document.querySelector('#full').getAttribute('href');

        // ArrowLeft -> back to notebook screenshot
        gallery.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true })); await wait(30);
        const backTitle = document.querySelector('#shot-title').textContent;

        // #next and #prev buttons
        document.querySelector('#next').click(); await wait(30);
        const nextBtnTitle = document.querySelector('#shot-title').textContent;
        document.querySelector('#prev').click(); await wait(30);
        const prevBtnTitle = document.querySelector('#shot-title').textContent;

        const focusables = [...gallery.querySelectorAll('button, a[href]')].every(el => el.getBoundingClientRect().width > 0);
        return { initialChecked, hiddenAfterOff, shownAfterOn, open0, shot0Title, shot0Full, shot0Src, shot1Title, shot1Full, backTitle, nextBtnTitle, prevBtnTitle, focusables };
      })()`);
      assert.equal(ipadControls.initialChecked, true);
      assert.equal(ipadControls.hiddenAfterOff, true, 'Illustrative notes toggle did not hide notes');
      assert.equal(ipadControls.shownAfterOn, true, 'Illustrative notes toggle did not restore notes');
      assert.equal(ipadControls.open0, true, 'Gallery dialog did not open');
      assert.match(ipadControls.shot0Title, /Notebook/i);
      assert.match(ipadControls.shot0Full, /assets\/notebook\.png$/);
      assert.match(ipadControls.shot1Title, /Customize toolbar/i);
      assert.match(ipadControls.shot1Full, /assets\/toolbar\.png$/);
      assert.match(ipadControls.backTitle, /Notebook/i);
      assert.match(ipadControls.nextBtnTitle, /Customize toolbar/i);
      assert.match(ipadControls.prevBtnTitle, /Notebook/i);
      assert.equal(ipadControls.focusables, true, 'Gallery controls must be visible and focusable');

      // Real Tab key moves focus inside gallery controls, and Escape closes native <dialog>
      await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
      await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Tab', code: 'Tab', windowsVirtualKeyCode: 9 });
      await new Promise(r => setTimeout(r, 40));
      assert.equal(await page.evalJs(`document.querySelector('#gallery').contains(document.activeElement)`), true, 'Tab focus escaped gallery dialog');

      await page.send('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
      await page.send('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
      await new Promise(r => setTimeout(r, 60));
      assert.equal(await page.evalJs(`document.querySelector('#gallery').open`), false, 'Escape did not close gallery dialog');

      // Toolbar preview trigger opens directly on shot 1 and Close button closes dialog
      const toolbarShotOk = await page.evalJs(`(async () => {
        document.querySelector('.detail [data-shot="1"]').click();
        await new Promise(r => setTimeout(r, 30));
        const g = document.querySelector('#gallery');
        const ok = g.open && /Customize toolbar/i.test(document.querySelector('#shot-title').textContent);
        g.querySelector('form button').click();
        await new Promise(r => setTimeout(r, 30));
        return ok && !g.open;
      })()`);
      assert.equal(toolbarShotOk, true, 'Toolbar screenshot modal open/close failed');

      // Test Reduce Motion media feature on iPad page
      await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
      const reducedDur = await page.evalJs(`getComputedStyle(document.querySelector('.notes')).transitionDuration`);
      assert.equal(reducedDur, '0s', `Reduce Motion did not zero transitions: ${reducedDur}`);
      await page.send('Emulation.setEmulatedMedia', { features: [] });

      // Flip theme on iPad page, then click "Cove for Mac" (../) and verify theme persists back on /cove/!
      const themeFlipped = await page.evalJs(`(() => { document.querySelector('#theme').click(); return document.documentElement.dataset.theme; })()`);
      assert.notEqual(themeFlipped, onIpad.theme, 'iPad theme button did not toggle theme');

      // Follow footer Privacy -> Support -> Mac and verify theme stays synced across all 4 routes!
      const navToPrivacy = new Promise(res => cdp.once('Page.loadEventFired', res));
      await page.evalJs(`document.querySelector('footer a[href="../privacy/"]').click()`);
      await Promise.race([navToPrivacy, new Promise((_, rej) => setTimeout(() => rej(new Error('Privacy nav timeout')), 10000))]);
      const onPrivacy = await page.evalJs(`(() => ({
        pathname: location.pathname,
        theme: document.documentElement.dataset.theme,
        overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
        nav: (${navCheckExpr})('header nav > a, header nav > button'),
      }))()`);
      assert.equal(onPrivacy.pathname, '/cove/privacy/', `expected /cove/privacy/, got ${onPrivacy.pathname}`);
      assert.equal(onPrivacy.theme, themeFlipped, `theme did not persist iPad -> Privacy (${themeFlipped} vs ${onPrivacy.theme})`);
      assert.ok(onPrivacy.overflow <= 1, `Privacy overflow: ${onPrivacy.overflow}px`);
      assert.deepEqual(onPrivacy.nav.overlaps, [], `Privacy nav overlap: ${onPrivacy.nav.overlaps.join(', ')}`);
      assert.ok(onPrivacy.nav.rowSpread <= 8, `Privacy nav wrapped (spread ${onPrivacy.nav.rowSpread}px)`);
      assert.equal(onPrivacy.nav.brandIcons, 1, `Privacy header should show 1 brand icon, saw ${onPrivacy.nav.brandIcons}`);

      const navToSupport = new Promise(res => cdp.once('Page.loadEventFired', res));
      await page.evalJs(`document.querySelector('header a[href="../support/"]').click()`);
      await Promise.race([navToSupport, new Promise((_, rej) => setTimeout(() => rej(new Error('Support nav timeout')), 10000))]);
      const onSupport = await page.evalJs(`(() => ({
        pathname: location.pathname,
        theme: document.documentElement.dataset.theme,
        overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
        nav: (${navCheckExpr})('header nav > a, header nav > button'),
      }))()`);
      assert.equal(onSupport.pathname, '/cove/support/', `expected /cove/support/, got ${onSupport.pathname}`);
      assert.equal(onSupport.theme, themeFlipped, `theme did not persist Privacy -> Support (${themeFlipped} vs ${onSupport.theme})`);
      assert.ok(onSupport.overflow <= 1, `Support overflow: ${onSupport.overflow}px`);
      assert.deepEqual(onSupport.nav.overlaps, [], `Support nav overlap: ${onSupport.nav.overlaps.join(', ')}`);
      assert.ok(onSupport.nav.rowSpread <= 8, `Support nav wrapped (spread ${onSupport.nav.rowSpread}px)`);
      assert.equal(onSupport.nav.brandIcons, 1, `Support header should show 1 brand icon, saw ${onSupport.nav.brandIcons}`);

      const navBackMac = new Promise(res => cdp.once('Page.loadEventFired', res));
      await page.evalJs(`document.querySelector('header a.brand[href="../"]').click()`);
      await Promise.race([navBackMac, new Promise((_, rej) => setTimeout(() => rej(new Error('Mac return nav timeout')), 10000))]);

      const backOnMac = await page.evalJs(`(() => ({
        pathname: location.pathname,
        theme: document.documentElement.dataset.theme,
        getHref: document.querySelector('#get')?.getAttribute('href'),
      }))()`);
      assert.equal(backOnMac.pathname, '/cove/', `expected return to /cove/, got ${backOnMac.pathname}`);
      assert.equal(backOnMac.theme, themeFlipped, `theme did not persist Support -> Mac (${themeFlipped} vs ${backOnMac.theme})`);
      assert.match(backOnMac.getHref || '', /\/Cove-[\d.]+-arm64\.dmg$/);

      // Cross-tab storage event updates Mac homepage theme immediately.
      const flippedViaStorage = themeFlipped === 'dark' ? 'light' : 'dark';
      const afterStorage = await page.evalJs(`(() => {
        window.dispatchEvent(new StorageEvent('storage', { key: 'cove-site-theme', newValue: ${JSON.stringify(flippedViaStorage)} }));
        return document.documentElement.dataset.theme;
      })()`);
      assert.equal(afterStorage, flippedViaStorage, `Mac storage listener did not sync theme to ${flippedViaStorage}`);

      assert.deepEqual(page.errors, [], `interactive JS errors: ${page.errors.join('; ')}`);
      assert.deepEqual(page.failedUrls, [], `interactive failed requests: ${page.failedUrls.join('; ')}`);
    } finally {
      await page.close();
    }

    // 4. Desktop, mobile & narrow checks on /cove/privacy/ and /cove/support/ (1280px, 390px, 320px).
    for (const targetUrl of [privacyUrl, supportUrl]) {
      for (const [w, h] of [[1280, 900], [390, 844], [320, 568]]) {
        const page = await openTarget(cdp, targetUrl, w, h);
        try {
          const res = await page.evalJs(`(() => ({
            overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
            nav: (${navCheckExpr})('header nav > a, header nav > button'),
          }))()`);
          assert.ok(res.overflow <= 1, `${targetUrl} overflow ${res.overflow}px at ${w}x${h}`);
          assert.deepEqual(res.nav.overlaps, [], `${targetUrl} nav overlap at ${w}x${h}: ${res.nav.overlaps.join(', ')}`);
          assert.ok(res.nav.rowSpread <= 8, `${targetUrl} nav wrapped at ${w}x${h} (spread ${res.nav.rowSpread}px)`);
          assert.equal(res.nav.brandIcons, 1, `${targetUrl} header should show 1 brand icon at ${w}x${h}, saw ${res.nav.brandIcons}`);
          assert.deepEqual(page.errors, [], `${targetUrl} JS errors at ${w}x${h}: ${page.errors.join('; ')}`);
          assert.deepEqual(page.failedUrls, [], `${targetUrl} failed requests at ${w}x${h}: ${page.failedUrls.join('; ')}`);
        } finally {
          await page.close();
        }
      }
    }

    console.log('qa-website: ok (/cove/ + /ipad/ + /privacy/ + /support/, responsive nav, light/dark sync across all 4 routes, Reduce Motion, gallery/keyboard, 0 errors, 0 overflow)');
  } finally {
    try { ws?.close(); } catch {}
    await chrome.cleanup();
    server.close();
  }
}

main().catch(err => {
  console.error(err);
  process.exit(1);
});
