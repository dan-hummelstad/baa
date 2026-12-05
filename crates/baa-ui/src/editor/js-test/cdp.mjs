// Headless Chrome over CDP: no window, no network, a throwaway profile in the temp folder.
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, existsSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';
const CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';

export async function launch() {
  const dir = mkdtempSync(join(tmpdir(), 'baa-editor-js-'));
  const proc = spawn(CHROME, ['--headless=new', '--remote-debugging-port=0', `--user-data-dir=${dir}`, '--no-first-run',
    '--no-default-browser-check', '--disable-background-networking', '--disable-component-update', '--disable-sync',
    '--host-resolver-rules=MAP * ~NOTFOUND', '--proxy-server=127.0.0.1:9', 'about:blank'], { stdio: 'ignore' });
  const portFile = join(dir, 'DevToolsActivePort');
  for (let i = 0; i < 100 && !existsSync(portFile); i++) await sleep(100);
  await sleep(200);
  const port = readFileSync(portFile, 'utf8').split('\n')[0];
  const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
  const page = targets.find(t => t.type === 'page');
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise(r => ws.addEventListener('open', r));
  let id = 0; const waiting = new Map(); const listeners = [];
  ws.addEventListener('message', m => {
    const msg = JSON.parse(m.data);
    if (msg.id && waiting.has(msg.id)) { waiting.get(msg.id)(msg); waiting.delete(msg.id); }
    else listeners.forEach(l => l(msg));
  });
  const send = (method, params = {}) => new Promise(r => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });
  const evaluate = async (expression) => {
    const r = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (r.error) throw new Error(JSON.stringify(r.error));
    if (r.result.exceptionDetails) throw new Error(r.result.exceptionDetails.exception?.description || JSON.stringify(r.result.exceptionDetails));
    return r.result.result.value;
  };
  const close = () => { ws.close(); proc.kill(); setTimeout(() => rmSync(dir, { recursive: true, force: true }), 500); };
  return { send, evaluate, close, on: f => listeners.push(f) };
}

// The editor document exactly as baa writes it: the line the engine harness runs, read from the repo.
export function writeScript(repo, html) {
  const line = readFileSync(join(repo, 'crates/baa-chromium/tests/mail-document.txt'), 'utf8').split('\n').find(l => l.includes('contentEditable'));
  const script = line.replace(/^eval /, '');
  const editor = readFileSync(join(repo, 'crates/baa-chromium/tests/mail-editor.html'), 'utf8').trimEnd();
  const literal = JSON.stringify(editor);
  if (!script.includes(literal)) throw new Error('editor literal not found');
  return script.replace(literal, () => JSON.stringify(html));
}
export const sleep = ms => new Promise(r => setTimeout(r, ms));
