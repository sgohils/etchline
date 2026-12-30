#!/usr/bin/env node
import { createHash } from 'node:crypto';
import { spawn } from 'node:child_process';
import { access, mkdtemp, readdir, readFile, rm } from 'node:fs/promises';
import { homedir, tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// Usage: node etchline-accessibility-harness.mjs /path/to/page.html '{"keypress":"Tab","focus":"reason","click":"save"}'
const [htmlArg, actionArg = '{}'] = process.argv.slice(2);
if (!htmlArg) throw new Error('Usage: node access-review.mjs <local.html> [actions.json]');
const viewer = /^http:\/\/127\.0\.0\.1:[0-9]+\/?$/.test(htmlArg);
const html = viewer ? null : resolve(htmlArg);
const action = JSON.parse(actionArg);
const timeoutMs = Math.min(20000, Math.max(100, Number(action.timeoutMs) || 10000));
const startupTimeoutMs = 20000;
const playwrightCache = join(homedir(), '.cache', 'ms-playwright');
const installed = await readdir(playwrightCache).catch(() => []);
const candidates = [
  process.env.CHROMIUM,
  ...installed.filter(name => /^chromium_headless_shell-\d+$/.test(name)).sort().reverse()
    .map(name => join(playwrightCache, name, 'chrome-headless-shell-linux64', 'chrome-headless-shell')),
  ...installed.filter(name => /^chromium-\d+$/.test(name)).sort().reverse()
    .map(name => join(playwrightCache, name, 'chrome-linux64', 'chrome')),
  '/usr/bin/chromium', '/usr/bin/google-chrome',
].filter(Boolean);
let executable;
for (const candidate of candidates) {
  try { await access(candidate); executable = candidate; break; } catch {}
}
if (!executable || typeof WebSocket !== 'function') {
  console.error('Chromium and Node with built-in WebSocket are required; set CHROMIUM to its executable path');
  process.exit(77);
}

const profile = await mkdtemp(join(tmpdir(), 'etchline-ax-'));
let browser;
let socket;
let nextId = 0;
const pending = new Map();
const eventWaiters = new Map();
function send(method, params = {}) {
  const id = ++nextId;
  const { sessionId, ...commandParams } = params;
  return new Promise((ok, fail) => {
    const timer = setTimeout(() => { pending.delete(id); fail(new Error(`CDP timeout: ${method}`)); }, timeoutMs);
    pending.set(id, { ok, fail, timer });
    socket.send(JSON.stringify({ id, method, params:commandParams, ...(sessionId ? { sessionId } : {}) }));
  });
}
function waitEvent(name) {
  return new Promise((ok, fail) => {
    const timer = setTimeout(() => { eventWaiters.delete(name); fail(new Error(`Event timeout: ${name}`)); }, timeoutMs);
    eventWaiters.set(name, { ok, timer });
  });
}
function onMessage(raw) {
  const msg = JSON.parse(raw);
  if (msg.id) {
    const p = pending.get(msg.id); if (!p) return;
    clearTimeout(p.timer); pending.delete(msg.id);
    msg.error ? p.fail(new Error(msg.error.message)) : p.ok(msg.result ?? {});
  } else if (msg.method && eventWaiters.has(msg.method)) {
    const p = eventWaiters.get(msg.method); clearTimeout(p.timer); eventWaiters.delete(msg.method); p.ok(msg.params);
  }
}
async function startBrowser(attempt) {
  const userData = join(profile, String(attempt));
  browser = spawn(executable, ['--headless=new', '--no-sandbox', '--disable-gpu', '--disable-dev-shm-usage', '--no-first-run', '--disable-background-networking', '--no-proxy-server', '--no-default-browser-check', '--remote-debugging-port=0', `--user-data-dir=${userData}`, 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] });
  let stderr = '';
  browser.stderr.setEncoding('utf8'); browser.stderr.on('data', s => { stderr = (stderr + s).slice(-12000); });
  const deadline = Date.now() + startupTimeoutMs;
  let wsUrl;
  while (Date.now() < deadline && browser.exitCode === null) {
    let m = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
    if (!m) {
      try {
        const [port, path] = (await readFile(join(userData, 'DevToolsActivePort'), 'utf8')).trim().split('\n');
        if (/^\d+$/.test(port) && path?.startsWith('/devtools/browser/')) m = { 1: `ws://127.0.0.1:${port}${path}` };
      } catch {}
    }
    if (m) { wsUrl = m[1]; break; }
    await new Promise(r => setTimeout(r, 30));
  }
  if (!wsUrl) throw new Error(`Chromium did not start within ${startupTimeoutMs}ms${browser.exitCode !== null ? ` (exit ${browser.exitCode})` : ''}: ${stderr.slice(-1200)}`);
  socket = new WebSocket(wsUrl);
  await new Promise((ok, fail) => {
    const t = setTimeout(() => fail(new Error('WebSocket connection timeout')), timeoutMs);
    socket.addEventListener('open', () => { clearTimeout(t); ok(); }, { once: true });
    socket.addEventListener('error', () => { clearTimeout(t); fail(new Error('WebSocket connection failed')); }, { once: true });
  });
}

try {
  for (let attempt = 0; ; attempt++) {
    try {
      await startBrowser(attempt);
      break;
    } catch (error) {
      if (socket && socket.readyState < WebSocket.CLOSING) socket.close();
      if (browser?.exitCode === null) browser.kill('SIGKILL');
      if (attempt === 1) throw error;
    }
  }
  socket.addEventListener('message', e => onMessage(e.data));
  socket.addEventListener('close', () => { for (const p of pending.values()) { clearTimeout(p.timer); p.fail(new Error('CDP connection closed')); } });
  const { targetId } = await send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await send('Target.attachToTarget', { targetId, flatten: true });
  const cdp = (method, params = {}) => send(method, { ...params, sessionId });
  await cdp('Page.enable'); await cdp('Runtime.enable'); await cdp('DOM.enable'); await cdp('Accessibility.enable');
  const loaded = waitEvent('Page.loadEventFired');
  await cdp('Page.navigate', { url: viewer ? htmlArg : pathToFileURL(html).href });
  await loaded;
  if (viewer) {
    const state = async (expression) => {
      const result = await cdp('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true});
      if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description || result.exceptionDetails.text);
      return result.result.value;
    };
    await state(`new Promise((resolve, reject) => {
      const deadline = Date.now() + 10000;
      function check() {
        if (typeof boardActive === 'function' && boardActive()) resolve(true);
        else if (Date.now() >= deadline) reject(Error('viewer board did not load'));
        else setTimeout(check, 25);
      }
      check();
    })`);
    const observations = [];
    const actions = Array.isArray(action) ? action : [action];
    for (const step of actions) {
      if (step.bookmark) {
        await state(`(async () => {
          const identity = await reviewProjectIdentity();
          await restoreBookmark({...currentBookmark(identity), ...${JSON.stringify(step.bookmark)}});
        })()`);
      }
      if (step.layer) {
        await state(`(() => {
          const selected = ${JSON.stringify(step.layer)};
          if (![...layer.options].some(option => option.value === selected)) throw Error('viewer layer unavailable');
          layer.value = selected;
          layer.dispatchEvent(new Event('change', {bubbles:true}));
        })()`);
      }
      observations.push(await state(`(async () => {
        const bookmark = currentBookmark(await reviewProjectIdentity());
        const activeLayer = bookmark.layer === "bottom" ? "B.Cu" : bookmark.layer === "top" ? "F.Cu" : bookmark.layer;
        return {...bookmark, active_layer:activeLayer};
      })()`));
    }
    console.log(JSON.stringify({observations}));
  } else {
  const keyCodes = { Tab: 9, Enter: 13, Escape: 27, ' ': 32, ArrowDown: 40, ArrowUp: 38 };
  const actions = Array.isArray(action) ? action : [action];
  if (actions.length > 20) throw new Error('at most 20 browser actions are supported');
  const observations = [];
  for (const step of actions) {
    if (step.focus) {
      const focus = await cdp('Runtime.evaluate', { returnByValue: true, expression:
        `(() => { const node = document.getElementById(${JSON.stringify(step.focus)});
                   node?.focus(); return document.activeElement === node; })()` });
      if (focus.result.value !== true) throw new Error(`could not focus ${step.focus}`);
    }
    if (step.keypress) {
      const key = step.keypress;
      const vk = keyCodes[key];
      if (!vk) throw new Error(`unsupported keypress ${key}`);
      const code = key === ' ' ? 'Space' : key;
      const params = { key, code, windowsVirtualKeyCode: vk };
      await cdp('Input.dispatchKeyEvent', { ...params, type: 'keyDown',
        ...(key === 'Enter' ? { text: '\r', unmodifiedText: '\r' } : {}) });
      await cdp('Input.dispatchKeyEvent', { ...params, type: 'keyUp' });
    }
    if (typeof step.text === 'string') await cdp('Input.insertText', { text: step.text });
    if (step.click) {
      const click = await cdp('Runtime.evaluate', { returnByValue: true, expression:
        `(() => { const node = document.getElementById(${JSON.stringify(step.click)});
                   if (!node) return false; node.click(); return true; })()` });
      if (click.result.value !== true) throw new Error(`could not click ${step.click}`);
    }
    const after = await cdp('Runtime.evaluate', { returnByValue: true,
      expression: '({ focused: document.activeElement.id, openFinding: document.body.dataset.openFinding || null })' });
    observations.push({ action: step, ...after.result.value });
  }
  const domState = await cdp('Runtime.evaluate', { returnByValue: true, expression: `(()=>{const e=document.activeElement;const attrs=['aria-controls','aria-labelledby','aria-describedby','aria-errormessage','aria-owns'];const associated={};for(const a of attrs)if(e?.hasAttribute(a))associated[a]=e.getAttribute(a).trim().split(/\\s+/);return {url:location.href,title:document.title,active:{tag:e?.tagName??null,id:e?.id||null,role:e?.getAttribute('role')??null,name:e?.getAttribute('aria-label')??e?.innerText?.trim()?.slice(0,160)??null,associated}}})()` });
  const ax = await cdp('Accessibility.getFullAXTree');
  const accessibilityTree = [];
  for (const node of ax.nodes ?? []) {
    if (node.ignored || !node.backendDOMNodeId) continue;
    const { node: dom } = await cdp('DOM.describeNode', { backendNodeId: node.backendDOMNodeId });
    const attrs = dom.attributes ?? [];
    const idIndex = attrs.findIndex((attribute, index) => index % 2 === 0 && attribute === 'id');
    if (idIndex < 0) continue;
    accessibilityTree.push({
      id: attrs[idIndex + 1], role: node.role?.value, name: node.name?.value,
      description: node.description?.value, value: node.value?.value,
      properties: Object.fromEntries((node.properties ?? []).filter(prop => prop.name !== 'url')
        .map(prop => [prop.name, prop.value?.value]))
    });
  }
  const state = await cdp('Runtime.evaluate', { returnByValue: true, expression:
    `({openFinding: document.body.dataset.openFinding || null,
        findingCount: document.getElementById('finding-list')?.children.length ?? 0,
        status: document.getElementById('review-status')?.textContent ?? null,
        statusSummary: document.getElementById('review-status-summary')?.textContent ?? null,
        state: document.body.dataset.findingState || null,
        decision: document.body.dataset.decision || null,
        focusTarget: document.body.dataset.focusTarget || null,
        findingScroll: document.getElementById('finding-list')?.scrollTop ?? 0,
        sort: document.body.dataset.sort || null,
        events: globalThis.reviewEvents ?? []})` });
  const { url, ...dom } = domState.result.value;
  const sha256 = createHash('sha256').update(await readFile(html)).digest('hex');
  console.log(JSON.stringify({ schema: 1, sha256, actions, observations, dom,
    state: state.result.value, accessibilityTree }, null, 2));
  }
} finally {
  if (socket?.readyState === WebSocket.OPEN) { try { await send('Browser.close'); } catch {} }
  if (socket && socket.readyState < WebSocket.CLOSING) socket.close();
  if (browser && browser.exitCode === null) {
    await Promise.race([new Promise(r=>browser.once('exit',r)),new Promise(r=>setTimeout(r,1200))]);
    if (browser.exitCode === null) { browser.kill('SIGKILL'); await Promise.race([new Promise(r=>browser.once('exit',r)),new Promise(r=>setTimeout(r,500))]); }
  }
  for (let attempt=0; attempt<4; attempt++) { try { await rm(profile, { recursive:true, force:true, maxRetries:4, retryDelay:100 }); break; } catch { await new Promise(r=>setTimeout(r,150)); } }
}
