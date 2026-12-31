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
  '.woff2': 'font/woff2',
  '.json': 'application/json; charset=utf-8',
  '.txt': 'text/plain; charset=utf-8',
  '.xml': 'application/xml; charset=utf-8',
};

function startServer() {
  return new Promise((resolveServer, rejectServer) => {
    const server = http.createServer((req, res) => {
      const reqPath = (req.url || '/').split(/[?#]/)[0];
      const rel = reqPath === '/' ? 'index.html' : reqPath.replace(/^\/+/, '');
      const full = resolve(docsDir, rel);
      if (!full.startsWith(docsDir)) {
        res.writeHead(403).end('forbidden');
        return;
      }
      try {
        const st = statSync(full);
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
      resolveServer({ server, url: `http://127.0.0.1:${addr.port}/` });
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
  }
}

async function openTarget(cdp, url, width, height) {
  const { targetId } = await cdp.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await cdp.send('Target.attachToTarget', { targetId, flatten: true });
  const send = (m, p = {}) => cdp.send(m, p, sessionId);
  const errors = [];
  const failedUrls = [];

  cdp.on('Runtime.exceptionThrown', p => {
    if (p.sessionId && p.sessionId !== sessionId) return;
    errors.push(`exception: ${p.exceptionDetails?.text || 'unknown'}`);
  });
  cdp.on('Runtime.consoleAPICalled', p => {
    if (p.type === 'error') errors.push(`console.error: ${p.args?.map(a => a.value || a.description).join(' ')}`);
  });
  cdp.on('Network.responseReceived', p => {
    if (p.response?.url?.startsWith('http://127.0.0.1') && p.response.status >= 400) {
      failedUrls.push(`${p.response.status} ${p.response.url}`);
    }
  });

  await send('Page.enable');
  await send('Runtime.enable');
  await send('Network.enable');
  await send('Emulation.setDeviceMetricsOverride', {
    width, height, deviceScaleFactor: 2, mobile: width < 500,
  });

  const loaded = new Promise(res => {
    const handler = () => res();
    cdp.on('Page.loadEventFired', handler);
  });
  await send('Page.navigate', { url });
  await Promise.race([loaded, new Promise((_, rej) => setTimeout(() => rej(new Error('page load timeout')), 15000))]);

  const evalJs = async expr => {
    const r = await send('Runtime.evaluate', { expression: expr, returnByValue: true, awaitPromise: true });
    if (r.exceptionDetails) throw new Error(`JS error: ${r.exceptionDetails.text}`);
    return r.result?.value;
  };
  const close = () => cdp.send('Target.closeTarget', { targetId });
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

    // 1. Check layout, zero errors, and zero overflow across desktop & mobile viewports.
    for (const [w, h] of [[1440, 900], [1280, 717], [390, 844], [320, 568]]) {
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
          return { overflow, videos, markupHidden };
        })()`);
        assert.ok(res.overflow <= 1, `horizontal overflow ${res.overflow}px at ${w}x${h}`);
        assert.equal(res.videos.length, 3, `expected 3 showcase videos at ${w}x${h}`);
        for (const v of res.videos) assert.ok(v.src && v.poster && v.tracks >= 1, `incomplete video card: ${JSON.stringify(v)}`);
        if (w >= 1280) assert.equal(res.markupHidden, true, `Markup strip should start closed on desktop (${w}px)`);
        assert.deepEqual(page.errors, [], `JS errors at ${w}x${h}: ${page.errors.join('; ')}`);
        assert.deepEqual(page.failedUrls, [], `failed local requests at ${w}x${h}: ${page.failedUrls.join('; ')}`);
      } finally {
        await page.close();
      }
    }

    // 2. Interactive checks on 1440x900: menus open & close on 2nd click, dark mode, H opens Markup, download card reveals.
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

        return { titleToggle, moreToggle, closedBeforeH, openAfterH, themeChanged: themeBefore !== themeAfter, darkOverflow, whileShown };
      })()`);

      assert.equal(check.titleToggle.ok, true, `#title menu toggle failed: ${JSON.stringify(check.titleToggle)}`);
      assert.equal(check.moreToggle.ok, true, `#more-menu toggle failed: ${JSON.stringify(check.moreToggle)}`);
      assert.equal(check.closedBeforeH, true, 'Markup strip should start closed before H shortcut');
      assert.equal(check.openAfterH, true, 'H shortcut should open Markup strip');
      assert.equal(check.themeChanged, true, '#look button did not toggle theme');
      assert.ok(check.darkOverflow <= 1, `dark mode horizontal overflow: ${check.darkOverflow}px`);
      assert.equal(check.whileShown, true, '#while download card did not appear on #get click');
      assert.deepEqual(page.errors, [], `interactive JS errors: ${page.errors.join('; ')}`);
      assert.deepEqual(page.failedUrls, [], `interactive failed requests: ${page.failedUrls.join('; ')}`);
    } finally {
      await page.close();
    }

    console.log('qa-website: ok (4 viewports, light/dark, 0 errors, 0 overflow, menus/H-shortcut/download-card verified)');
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
