// editor.js run command by command in headless Chrome, on the document the engine harness writes.
// Run: node crates/baa-ui/src/editor/js-test/test.mjs   (needs Google Chrome in /Applications; opens no window)
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { launch, writeScript, sleep } from './cdp.mjs';

const repo = process.argv[2] ?? join(dirname(fileURLToPath(import.meta.url)), '../../../../..');
const editorJs = readFileSync(join(repo, 'crates/baa-ui/src/editor/editor.js'), 'utf8');
const c = await launch();
let pass = 0; const fails = [];

const ev = (s) => c.evaluate(s);
const call = (name, ...args) => ev(`baaEd.${name}(${args.map((a) => JSON.stringify(a ?? null)).join(',')})`);
const html = async () => (await call('read')).html;
const state = () => call('state');
const open = async (h) => {
  await ev(writeScript(repo, h));
  for (let i = 0; i < 50; i++) { if ((await ev(`baaEd.state().ready`))) break; await sleep(50); }
  await ev(`frames[0].focus()`);
};
await ev(`window.T = {
  d: () => frames[0].document,
  text(sel, i = 0) { const w = T.d().createTreeWalker(T.d().querySelector(sel), NodeFilter.SHOW_TEXT); let n; for (let k = 0; k <= i; k++) n = w.nextNode(); return n; },
  set(r) { const s = T.d().getSelection(); s.removeAllRanges(); s.addRange(r); },
  range(sel, a, b, i = 0) { const n = T.text(sel, i); const r = T.d().createRange(); r.setStart(n, a); r.setEnd(n, b ?? a); T.set(r); },
  all(sel) { const r = T.d().createRange(); r.selectNodeContents(T.d().querySelector(sel)); T.set(r); },
  across(s1, a, s2, b) { const r = T.d().createRange(); r.setStart(T.text(s1), a); r.setEnd(T.text(s2), b); T.set(r); },
  cell(i = 0) { const r = T.d().createRange(); r.setStart(T.d().querySelectorAll('td,th')[i], 0); r.collapse(true); T.set(r); },
  file(name, type = 'image/png') { const b = atob(T.png(4, 4).split(',')[1]); return new File([Uint8Array.from(b, (c) => c.charCodeAt(0))], name, { type }); },
  png(w, h) { const cv = document.createElement('canvas'); cv.width = w; cv.height = h; const g = cv.getContext('2d'); g.fillStyle = '#f00'; g.fillRect(0, 0, w, h); return cv.toDataURL('image/png'); }
}`);
await ev(editorJs);
await call('look', 'font-family: -apple-system, Helvetica, Arial, sans-serif; font-size: 11pt');
const sel = (fn, ...a) => ev(`T.${fn}(${a.map((x) => JSON.stringify(x)).join(',')})`);

const log = (name, h) => console.log(`  ${name}: ${typeof h === 'string' ? h : JSON.stringify(h)}`);
function check(name, ok, detail = '') {
  if (ok) pass++; else { fails.push(`${name} ${detail}`); console.log(`  FAIL ${name} ${detail}`); }
}
const has = (name, h, re) => check(name, re.test(h), `-> ${h}`);
const not = (name, h, re) => check(name, !re.test(h), `-> ${h}`);
const section = (n) => console.log(`\n## ${n}`);
const PNG = await ev(`T.png(4, 4)`);
const WIDE = await ev(`T.png(2000, 100)`);
const waitImg = async () => { for (let i = 0; i < 40; i++) { if (await ev(`[...T.d().querySelectorAll('img')].every(i=>i.complete&&i.getAttribute('width'))`)) return; await sleep(50); } };
const noSrc = (h) => h.replace(/src="[^"]*"/g, 'src=...');
const noStyle = (h) => h.replace(/ style="[^"]*"/g, '');

section('read before ready / ready');
await ev(`document.open(); document.write('<body>x</body>'); document.close()`);
let r0 = await call('read');
check('read before ready', r0 && typeof r0.html === 'string' && typeof r0.text === 'string', JSON.stringify(r0));
check('state before ready', (await state()).ready === false);
await ev(`delete window.baaEd`); await ev(editorJs);
await call('look', 'font-family: -apple-system, Helvetica, Arial, sans-serif; font-size: 11pt');
await open('<div>hello</div>');
let s0 = await state();
log('state', s0);
check('ready', s0.ready === true);
check('state keys', ['stamp','on','font','size','color','highlight','link','image','table','undo','redo','painter','note','text'].every((k) => k in s0), Object.keys(s0).join());
const bodyStyle = await ev(`T.d().body.getAttribute('style')`);
check('body style', /11pt/.test(bodyStyle) && /-apple-system/.test(bodyStyle), bodyStyle);
check('body style not in innerHTML', !/style/.test(await html()));
check('size 11, the body font reads as default', s0.size === 11 && s0.font === '', `${s0.size} ${s0.font}`);
check('color #000000', s0.color === '#000000', s0.color);

section('exec');
let h;
for (const [cmd, re, stateKey] of [
  ['bold', /<b>ell<\/b>/, 'bold'], ['italic', /<i>ell<\/i>/, 'italic'], ['underline', /<u>ell<\/u>/, 'underline'],
  ['strikeThrough', /<(s|strike)>ell<\/(s|strike)>/, 'strike'], ['subscript', /<sub>ell<\/sub>/, 'sub'], ['superscript', /<sup>ell<\/sup>/, 'sup']]) {
  await open('<div>hello</div>');
  await sel('range', 'div', 1, 4);
  await call('exec', cmd);
  h = await html(); log(cmd, h); has('exec ' + cmd, h, re);
  const st = await state(); check(`state on ${stateKey}`, st.on.includes(stateKey), JSON.stringify(st.on));
  not('no style attr ' + cmd, h, /style=/);
  await call('exec', cmd);
  not('toggle off ' + cmd, await html(), /<(b|i|u|s|strike|sub|sup)>/);
}
await open('<div>a</div><div>b</div>');
await sel('across', 'div', 0, 'div:nth-child(2)', 1);
await call('exec', 'insertUnorderedList'); h = await html(); log('ul', h); has('ul', h, /<ul>.*<li>a<\/li>.*<li>b<\/li>.*<\/ul>/s);
check('state ul', (await state()).on.includes('ul'));
await call('exec', 'insertUnorderedList');
await open('<div>a</div><div>b</div>'); await sel('across', 'div', 0, 'div:nth-child(2)', 1);
await call('exec', 'insertOrderedList'); h = await html(); log('ol', h); has('ol', h, /<ol>/);
check('state ol', (await state()).on.includes('ol'));
await call('exec', 'indent'); h = await html(); log('indent in list', h); has('indent in list nests', h, /<ol>.*<ol>/s); not('no list directly in list', h, /<(ul|ol)>\s*<(ul|ol)>/);
await open('<div>text</div>'); await sel('range', 'div', 1);
await call('exec', 'indent'); h = await html(); log('indent outside list', h); has('indent blockquote', h, /<blockquote[^>]*margin/);
check('indent is not quote', !(await state()).on.includes('quote'), JSON.stringify((await state()).on));
await call('exec', 'outdent'); h = await html(); log('outdent', h); not('outdent', h, /blockquote/);
await open('<div>text</div>'); await sel('range', 'div', 2);
await call('exec', 'insertHorizontalRule'); h = await html(); log('hr', h); has('hr', h, /<hr>/);
await call('exec', 'bogus'); check('unknown exec ignored', (await html()) === h);
await open('<div>hello</div>'); await sel('range', 'div', 0, 5);
await call('exec', 'bold'); check('undo enabled', (await state()).undo === true);
await call('exec', 'undo'); h = await html(); log('undo', h); not('undo bold', h, /<b>/);
check('redo enabled', (await state()).redo === true);
await call('exec', 'redo'); has('redo bold', await html(), /<b>hello<\/b>/);

section('align');
for (const a of ['left', 'center', 'right', 'justify']) {
  await open('<div>hello</div>'); await sel('range', 'div', 1);
  if (a === 'left') await call('align', 'right');
  await call('align', a); h = await html(); log('align ' + a, h); has('align ' + a, h, new RegExp(`text-align: ?${a}`));
  check('state align ' + a, (await state()).on.includes(a), JSON.stringify((await state()).on));
}
await open('<div>hello</div>'); await sel('range', 'div', 1); await call('align', 'bogus'); not('align bogus', await html(), /style/);
check('default align left', (await state()).on.includes('left') && (await state()).on.includes('ltr'));

section('block');
const BL = { h1: /<h1>x/, h2: /<h2>x/, h3: /<h3>x/, quote: /<blockquote[^>]*border-left[^>]*>x/, code: /<pre[^>]*background-color: ?#f4f4f4[^>]*>x/, title: /<p[^>]*font-size: ?28pt[^>]*>x/, subtitle: /<p[^>]*#595959[^>]*>x/ };
for (const [k, re] of Object.entries(BL)) {
  await open('<div>x</div><div>y</div>'); await sel('range', 'div', 1);
  await call('block', k); h = await html(); log('block ' + k, h); has('block ' + k, h, re);
  not('block no rgb ' + k, h, /rgb\(/);
  check('state kind ' + k, (await state()).on.includes(k), JSON.stringify((await state()).on));
  check('only first block ' + k, /<div>y<\/div>/.test(h), h);
  await call('block', k); h = await html(); log('toggle back ' + k, h);
  has('toggle back ' + k, h, /^<div>x<\/div><div>y<\/div>$/);
  check('state normal ' + k, (await state()).on.includes('normal'));
}
await open('<div>a</div><div>b</div><div>c</div>'); await sel('across', 'div', 0, 'div:nth-child(2)', 1);
await call('block', 'h2'); h = await html(); log('block multi', h); has('block multi', h, /<h2>a<\/h2><h2>b<\/h2><div>c<\/div>/);
await call('block', 'title'); h = await html(); log('h2 -> title', h); has('h2 to title', h, /<p[^>]*28pt[^>]*>a<\/p><p[^>]*28pt[^>]*>b/);
await call('block', 'normal'); h = await html(); log('title -> normal', h); has('title to normal', h, /^<div>a<\/div><div>b<\/div><div>c<\/div>$/);
await open('<div>x</div>'); await sel('range', 'div', 1); await call('align', 'center'); await call('block', 'quote'); h = await html(); log('quote keeps text-align', h); has('keep text-align', h, /text-align: ?center/);
await call('block', 'quote'); h = await html(); log('quote toggled off keeps text-align', h); has('keep text-align after toggle', h, /text-align: ?center/);
await open('<div>x</div>'); await sel('range', 'div', 1); await call('block', 'bogus'); check('block bogus', (await html()) === '<div>x</div>');

section('font, size, color, highlight');
await open('<div>hello world</div>'); await sel('range', 'div', 0, 5);
await call('font', 'Georgia, serif'); h = await html(); log('font', h); has('font', h, /<span style="font-family: ?Georgia, serif;?">hello<\/span> world/); not('no font tag', h, /<font/);
check('state font', (await state()).font === 'Georgia', (await state()).font);
await call('font', "'Times New Roman', Times, serif"); h = await html(); log('font 2', h); has('font replaced', h, /<span style="font-family: ?(&quot;|")?Times New Roman(&quot;|")?, Times, serif;?">hello<\/span>/); not('old font gone', h, /Georgia/);
check('state font 2', (await state()).font === 'Times New Roman', (await state()).font);
await call('font', null); h = await html(); log('font null', h); check('font null', h === '<div>hello world</div>', h);
await call('font', 'x; background: url(http://e.com/a)'); check('font injection refused', (await html()) === '<div>hello world</div>');
await sel('range', 'div', 0, 5);
await call('size', 18); h = await html(); log('size 18', h); has('size 18', h, /<span style="font-size: ?18pt;?">hello<\/span> world/); not('no font tag', h, /<font/);
check('state size', (await state()).size === 18, (await state()).size);
await call('size', 9); h = await html(); log('size 9 over 18', h); has('size override', h, /font-size: ?9pt/); not('18 gone', h, /18pt/);
await call('grow', 1); check('grow +1 from 9 -> 10', (await state()).size === 10, (await state()).size);
await call('grow', 1); check('grow +1 -> 10.5', (await state()).size === 10.5, (await state()).size);
await call('grow', -1); await call('grow', -1); check('grow -1 -> 9', (await state()).size === 9, (await state()).size);
await open('<div>hello</div>'); await sel('range', 'div', 0, 5);
await call('grow', 1); check('grow default 11 -> 12', (await state()).size === 12, (await state()).size);
await call('size', 'big'); await call('size', -3);
await open('<div>hello</div>'); await sel('range', 'div', 0, 5); await call('color', '#ff0000'); h = await html(); log('color', h); has('color hex', h, /color: ?#ff0000/); not('no rgb', h, /rgb/); not('no font', h, /<font/);
check('state color', (await state()).color === '#ff0000', (await state()).color);
await call('color', '#0000ff'); h = await html(); has('color override', h, /#0000ff/); not('red gone', h, /#ff0000/);
await call('color', null); h = await html(); log('color null', h); not('color null', h, /color/);
await call('color', 'red'); not('invalid color ignored', await html(), /red/);
await sel('range', 'div', 1, 4); await call('highlight', '#ffff00'); h = await html(); log('highlight', h); has('highlight', h, /background-color: ?#ffff00/); not('no rgb', h, /rgb/);
await sel('range', 'span', 1, 2); check('state highlight', (await state()).highlight === '#ffff00', (await state()).highlight);
await sel('all', 'span'); await call('highlight', null); h = await html(); log('highlight null', h); not('highlight null', h, /background/);
await open('<div>aaa <span style="font-size:20pt;color:#00ff00">bbb</span> ccc</div>'); await sel('all', 'div');
await call('size', 12); await call('color', '#123456'); h = await html(); log('nested override', h); not('nested 20pt gone', h, /20pt/); not('nested green gone', h, /00ff00/); has('12pt', h, /12pt/);
await open('<div><font face="Arial" size="3" color="#ff0000">legacy</font> <span style="background-color: rgba(0, 0, 0, 0); color: rgb(1, 2, 3); font-size: 16px">px</span><span>plain</span></div>');
await sel('range', 'div', 0, 1); await call('exec', 'bold'); h = await html(); log('normalise', h);
not('font converted', h, /<font/); has('face -> span', h, /<span style="font-family: ?Arial; ?font-size: ?12pt; ?color: ?#ff0000;?">/); has('rgb->hex', h, /color: #010203/); has('px->pt', h, /font-size: 12pt/); not('transparent dropped', h, /rgba/); not('plain span unwrapped', h, /<span>/);

section('clear');
await open('<div><b>bo</b><i><span style="font-family: Georgia; color: #ff0000; background-color: #ffff00; font-size: 20pt">xx</span></i> <a href="https://e.com/">lk</a></div>');
await sel('all', 'div'); await call('clear'); h = await html(); log('clear', h);
not('clear marks', h, /<(b|i)>/); not('clear styles', h, /font-family|color|font-size/); has('clear keeps link', h, /<a href="https:\/\/e.com\/">lk<\/a>/);
await open('<h1 style="text-align:center">x</h1>'); await sel('range', 'h1', 1); await call('clear'); h = await html(); log('clear block', h); has('clear block normal', h, /<div[^>]*>x<\/div>/); has('clear keeps align', h, /text-align: ?center/);

section('changeCase');
const CASE = { lower: 'hello world. second one', upper: 'HELLO WORLD. SECOND ONE', words: 'Hello World. Second One', sentence: 'Hello world. Second one' };
for (const [m, want] of Object.entries(CASE)) {
  await open(m === 'words' ? '<div>hello <b>world</b>. second one</div>' : '<div>hELLO <b>wORLD</b>. sECOND oNE</div>');
  await sel('all', 'div'); await call('changeCase', m); h = await html(); log('case ' + m, h);
  const text = (await call('read')).text.replace(/\s+$/, '');
  check('case text ' + m, text === want, `${text} / ${want}`);
  has('case keeps <b> ' + m, h, /<b>[^<]+<\/b>/);
  check('selection kept ' + m, (await state()).text.replace(/\s+$/, '') === want, JSON.stringify((await state()).text));
}
await open('<div>one <b>two</b> three</div>'); await sel('across', 'div', 2, 'b', 2); await call('changeCase', 'upper'); h = await html(); log('case partial', h);
has('case partial', h, /^<div>on(E|e) ?<b>TW<\/b>|^<div>onE <b>TWo<\/b>/);
await call('exec', 'undo'); h = await html(); log('case undo', h); has('case undo', h, /^<div>one <b>two<\/b> three<\/div>$/);
await call('changeCase', 'bogus');

section('lineHeight spacing dir');
await open('<div>a</div><div>b</div>'); await sel('across', 'div', 0, 'div:nth-child(2)', 1);
for (const v of ['1', '1.15', '1.5', '2']) { await call('lineHeight', v); h = await html(); has('line ' + v, h, new RegExp(`line-height: ?${v.replace('.', '\\.')};`)); check('state line ' + v, (await state()).on.includes('line:' + v), JSON.stringify((await state()).on)); }
log('lineHeight', await html());
await call('lineHeight', '3'); not('line 3 ignored', await html(), /line-height: ?3/);
for (const v of [0, 6, 12]) { await call('spacing', v); h = await html(); has('spacing ' + v, h, new RegExp(`margin-bottom: ?${v}(pt|px)`)); check('state space ' + v, (await state()).on.includes('space:' + v), JSON.stringify((await state()).on)); }
log('spacing', await html());
await call('dir', 'rtl'); h = await html(); log('dir rtl', h); check('dir both blocks', (h.match(/dir="rtl"/g) || []).length === 2, h);
check('state rtl', (await state()).on.includes('rtl') && (await state()).on.includes('right'), JSON.stringify((await state()).on));
await call('dir', 'ltr'); has('dir ltr', await html(), /dir="ltr"/); await call('dir', 'up'); has('dir up ignored', await html(), /dir="ltr"/);
await open('bare'); await ev(`(()=>{const d=T.d(); const r=d.createRange(); r.setStart(d.body.firstChild,1); T.set(r)})()`);
await call('lineHeight', '2'); h = await html(); log('bare text lineHeight', h); has('bare text gets block', h, /<div style="line-height: ?2;?">bare<\/div>/);

section('painter');
await open('<div><b><span style="font-family: Georgia, serif; font-size: 18pt; color: #ff0000; background-color: #ffff00">source</span></b> target</div>');
await sel('range', 'span', 1, 3); await call('painter'); const ps = await state(); log('painter armed', ps.on);
check('painter armed', ps.painter === true && ps.on.includes('painter'));
await ev(`(()=>{const d=T.d(); const r=d.createRange(); const t=d.querySelector('div').lastChild; r.setStart(t,1); r.setEnd(t,7); T.set(r); d.body.dispatchEvent(new MouseEvent('mouseup',{bubbles:true}))})()`);
h = await html(); log('painter applied', h);
has('painter bold', h, /<b>[^]*target<\/b>|<b>[^<]*<span[^>]*>target/); has('painter font', h, /Georgia/); has('painter size', h, /18pt/); has('painter color', h, /#ff0000/); has('painter hl', h, /#ffff00/);
check('painter disarmed', (await state()).painter === false);
await call('painter'); await call('painter'); check('painter toggles off', (await state()).painter === false);
await sel('range', 'span', 0, 2); await call('painter');
await sel('range', 'div', 0, 1, 1); await call('painterApply'); log('painterApply', await html()); check('painterApply disarms', (await state()).painter === false);

section('link');
await open('<div>hello world</div>'); await sel('range', 'div', 0, 5); await call('link', 'https://e.com/', '');
h = await html(); log('link on selection', h); has('createLink', h, /<a href="https:\/\/e.com\/">hello<\/a> world/);
check('state link', JSON.stringify((await state()).link) === JSON.stringify({ href: 'https://e.com/', text: 'hello' }), JSON.stringify((await state()).link));
await sel('range', 'a', 1); await call('link', 'https://f.com/', 'greetings'); h = await html(); log('edit link', h); has('edit link', h, /<a href="https:\/\/f.com\/">greetings<\/a>/);
await call('unlink'); h = await html(); log('unlink', h); check('unlink', h === '<div>greetings world</div>', h);
await sel('range', 'div', 3); await call('link', 'mailto:a@b.c', 'mail me'); h = await html(); log('insert link', h); has('insert link', h, /<a href="mailto:a@b.c">mail me<\/a>/);
await open('<div>hello</div>'); await sel('range', 'div', 5); await call('link', 'https://e.com/', ''); h = await html(); log('insert link href as text', h); has('link text = href', h, /<a href="https:\/\/e.com\/">https:\/\/e.com\/<\/a>/);
await open('<div>hello world</div>'); await sel('range', 'div', 0, 5); await call('link', 'https://e.com/', 'other'); h = await html(); log('selection + different text', h); has('different text inserts new link', h, /<a href="https:\/\/e.com\/">other<\/a>/);
await open('<div>pick me</div>'); await sel('range', 'div', 0, 4); check('state text', (await state()).text === 'pick', (await state()).text);
await sel('range', 'div', 2); check('state text collapsed empty', (await state()).text === '');

section('images');
await open('<div>ab</div>'); await sel('range', 'div', 1); await call('insertImage', PNG, 'tiny', null); await waitImg();
h = await html(); log('insertImage', noSrc(h)); has('img inserted', h, /<img[^>]*src="data:image\/png;base64,/); has('alt', h, /alt="tiny"/); has('size natural', h, /width="4"/); has('height', h, /height="4"/);
let st = await state(); log('image state', st.image);
check('image selected', st.image && st.image.alt === 'tiny' && st.image.natural[0] === 4 && st.image.align === 'inline', JSON.stringify(st.image));
await call('image', 'width', 'small'); h = await html(); has('small', h, /width="240"/); has('small h', h, /height="240"/);
await call('image', 'width', 'medium'); has('medium', await html(), /width="480"/);
await call('image', 'width', 'original'); has('original', await html(), /width="4"/);
await call('image', 'width', 'fit'); has('fit', await html(), /width="4"/);
await call('image', 'width', 100); has('number', await html(), /width="100"/); not('no width style', await html(), /style="[^"]*width/);
await call('image', 'alt', 'new "alt"'); has('alt op', await html(), /alt="new &quot;alt&quot;"/);
for (const a of ['left', 'right', 'center']) {
  await call('image', 'align', a); h = await html(); log('align img ' + a, noSrc(h));
  check('state align ' + a, (await state()).image.align === a, JSON.stringify((await state()).image));
  if (a === 'center') has('center', h, /display: ?block; ?margin: ?0(px)? auto/); else { has('float', h, new RegExp(`float: ?${a}`)); has('align attr', h, new RegExp(`align="${a}"`)); }
}
await call('image', 'align', 'inline'); h = await html(); not('inline clears', h, /float|display|align=|style=/);
await call('image', 'remove'); h = await html(); log('image remove', h); not('removed', h, /<img/);
await open('<div>ab</div>'); await sel('range', 'div', 1); await call('insertImage', WIDE, '', null); await waitImg();
h = await html(); log('wide fits', noSrc(h)); const bw = await ev(`T.d().body.clientWidth`);
has('wide scaled', h, new RegExp(`width="${bw}"`)); has('wide height ratio', h, new RegExp(`height="${Math.round(bw / 20)}"`));
await call('image', 'width', 'original'); has('original wide', await html(), /width="2000"/);
await call('image', 'width', 'fit'); has('fit wide', await html(), new RegExp(`width="${bw}"`));
await open('<div>aaa</div><div>bbb</div>');
const pt2 = await ev(`(()=>{const r=T.d().querySelectorAll('div')[1].getBoundingClientRect(); return [r.left+3, r.top+r.height/2]})()`);
await sel('range', 'div', 0); await call('insertImage', PNG, 'dropped', pt2); await waitImg(); h = await html(); log('insertImage at', noSrc(h));
has('at: second block', h, /<div>aaa<\/div><div>[^]*<img[^>]*>[^]*bbb<\/div>/);
for (const bad of ['data:text/html;base64,AAAA', 'https://e.com/a.png', 'data:image/svg+xml;base64,AAAA', 'javascript:1']) { await open('<div>x</div>'); await sel('range', 'div', 1); await call('insertImage', bad, '', null); not('refuse ' + bad, await html(), /<img/); }
await open('<div>x</div>'); await sel('range', 'div', 1); await call('insertImage', PNG, 'a', null); await waitImg(); await call('exec', 'undo'); h = await html(); log('undo image', h); not('undo image', h, /<img/);
await open('<div>x</div>'); await sel('range', 'div', 1); await call('insertImage', PNG, 'a', null); await waitImg(); await sel('range', 'div', 0);
await ev(`T.d().querySelector('img').dispatchEvent(new MouseEvent('click',{bubbles:true}))`); check('click selects image', (await state()).image !== null);

section('tables');
await open('<div>x</div>'); await sel('range', 'div', 1); await call('table', 2, 3);
h = await html(); log('table', h); has('table attrs', h, /<table border="1" cellpadding="6" cellspacing="0" style="border-collapse: ?collapse; ?border: ?1px solid #999999;?">/);
check('cells', (h.match(/<td style="border: ?1px solid #999999; padding: ?6px; min-width: ?48px;"><br><\/td>/g) || []).length === 6, h);
has('div after', h, /<\/table><div><br><\/div>/);
st = await state(); check('state table', JSON.stringify(st.table) === JSON.stringify({ rows: 2, cols: 3, header: false, borders: true }), JSON.stringify(st.table));
const cnt = async () => ev(`(()=>{const t=T.d().querySelector('table'); return t ? [t.rows.length, t.rows[0].cells.length] : null})()`);
const ops = [['rowAbove', [3, 3]], ['rowBelow', [4, 3]], ['colLeft', [4, 4]], ['colRight', [4, 5]], ['delRow', [3, 5]], ['delCol', [3, 4]]];
for (const [op, want] of ops) {
  await sel('cell', 0);
  await call('tableOp', op); const n = await cnt(); h = await html(); log('tableOp ' + op, noStyle(h));
  check('tableOp ' + op, JSON.stringify(n) === JSON.stringify(want), JSON.stringify(n));
  check('caret in table after ' + op, (await state()).table !== null);
}
await ev(`T.d().querySelector('td').textContent = 'A'`);
await sel('cell', 1);
await call('tableOp', 'header'); h = await html(); log('header on', noStyle(h)); has('header th', h, /<tr><th/); check('state header', (await state()).table.header === true);
await call('tableOp', 'header'); h = await html(); not('header off', h, /<th/); check('header content kept', /A/.test(h));
await call('tableOp', 'borders'); h = await html(); log('borders off', h.slice(0, 200)); has('border 0', h, /<table border="0"/); not('no 1px border', h, /1px solid #999999/); check('state borders false', (await state()).table.borders === false);
await call('tableOp', 'borders'); h = await html(); has('border 1', h, /<table border="1"/); has('border styles back', h, /1px solid #999999/);
await call('cellColor', '#ffcc00'); h = await html(); log('cellColor', h.slice(0, 400)); has('cell bg', h, /<td[^>]*background-color: ?#ffcc00[^>]*bgcolor="#ffcc00"|<td[^>]*bgcolor="#ffcc00"[^>]*background-color: ?#ffcc00/);
await call('cellColor', null); not('cell bg removed', await html(), /bgcolor|ffcc00/);
await call('exec', 'undo'); log('table undo', noStyle(await html())); check('table still exists after undo', (await cnt()) !== null);
await sel('cell', 0);
await call('tableOp', 'delTable'); h = await html(); log('delTable', h); not('delTable', h, /<table/);
await open('<div>x</div>'); await sel('range', 'div', 1); await call('table', 1, 1);
await sel('cell', 0); await call('tableOp', 'delRow'); not('delRow on last row removes table', await html(), /<table/);
await call('table', 0, 3); await call('table', 100, 3); await call('tableOp', 'rowAbove');

section('insertText, insertHtml, clean');
await open('<div>ab</div>'); await sel('range', 'div', 1); await call('insertText', 'XY'); h = await html(); log('insertText', h); check('insertText', h === '<div>aXYb</div>', h);
await call('insertText', 'l1\nl2'); log('insertText newline', await html());
await open('<div>ab</div>'); await sel('range', 'div', 1);
const hostile = '<!-- c --><p class="c" id="i" data-x="1" style="color:red;background:url(http://e.com/x);position:fixed;width:expression(alert(1))" onclick="x()">t<o:p></o:p></p>' +
  '<script>window.hacked=1</script><style>p{x:y}</style><img src="x" onerror="alert(1)"><img src="https://e.com/r.png" srcset="a 1x"><img src="data:text/html;base64,AAAA"><img src="' + PNG + '">' +
  '<a href="javascript:alert(1)" target="_blank" onmouseover="x()">bad</a><a href="https://e.com/ok" target="_top">ok</a><a href="mailto:a@b.c">m</a><a href="data:text/html,x">d</a>' +
  '<iframe src="https://e.com"></iframe><form action="https://e.com"><input name="a"><button>go</button>formtext</form><svg><circle/></svg><video src="x"></video><span style="font-weight:bold;MSO-bidi:1">kept</span>' +
  '<table background="https://e.com/b.png"><tr><td background="x">c</td></tr></table><base href="https://e.com"><meta http-equiv="refresh" content="0;url=https://e.com"><link rel="stylesheet" href="https://e.com/c.css">';
await call('insertHtml', hostile); h = await html(); log('hostile insertHtml', h.replace(PNG, 'PNG'));
for (const [n, re] of [['script', /<script|hacked/i], ['onerror', /onerror|onclick|onmouseover/i], ['javascript:', /javascript:/i], ['url(', /url\(/i], ['expression', /expression/i], ['position', /position/i], ['class/id', /class=|id="|data-x/], ['iframe', /<iframe/], ['form', /<form|<input|<button/], ['o:p', /o:p/], ['svg', /<svg|circle/], ['video', /<video/], ['style block', /<style/], ['target', /target=/], ['srcset', /srcset/], ['data:text/html', /data:text\/html/], ['base/meta/link', /<base|<meta|<link/], ['bg attr', /background=/], ['comment', /<!--/], ['form text', /formtext/]]) not('clean: no ' + n, h, re);
has('remote img kept', h, /<img src="https:\/\/e.com\/r.png">/); has('png img kept', h, /<img src="data:image\/png;base64/); has('ok link kept', h, /<a href="https:\/\/e.com\/ok">ok<\/a>/); has('mailto kept', h, /<a href="mailto:a@b.c">m<\/a>/);
has('bold style kept', h, /font-weight: ?bold/);
check('window.hacked unset', (await ev(`window.hacked === undefined && frames[0].hacked === undefined`)));
await open('<div>ab</div>'); await sel('range', 'div', 1);
await call('insertHtml', '<p class="MsoNormal">Word<o:p>&nbsp;</o:p></p><!--[if gte mso 9]><xml>x</xml><![endif]-->'); h = await html(); log('word html', h); not('word o:p', h, /o:p|MsoNormal|xml/);

section('paste');
await open('<div>ab</div>'); await sel('range', 'div', 1);
const pasteHtml = (htmlText, plain = null) => `(()=>{const dt=new DataTransfer(); ${htmlText ? `dt.setData('text/html',${JSON.stringify(htmlText)});` : ''} ${plain ? `dt.setData('text/plain',${JSON.stringify(plain)});` : ''} const e=new ClipboardEvent('paste',{clipboardData:dt,bubbles:true,cancelable:true}); T.d().body.dispatchEvent(e); return e.defaultPrevented})()`;
let prevented = await ev(pasteHtml('<meta charset=utf-8><!--StartFragment--><b onclick="x()">PASTED</b><script>1</script><!--EndFragment-->', 'PASTED'));
h = await html(); log('paste html', h); check('paste html prevented', prevented === true); has('paste html cleaned', h, /<b>PASTED<\/b>/); not('paste no script/onclick', h, /script|onclick|meta/);
await open('<div>x</div>'); await sel('range', 'div', 1);
await call('insertHtml', '<!--a--><p style="background-color: rgba(0, 0, 0, 0.05); color: rgba(1, 2, 3, 1)">t</p><!--b--><b>u</b><!--c-->');
h = await ev(`frames[0].document.body.innerHTML`); log('comments and colours', h);
not('every comment goes', h, /<!--/); has('a see-through colour stays', h, /rgba\(0, 0, 0, 0\.05\)/); has('an opaque rgba is hex', h, /color: #010203/);
await open('<div>ab</div>'); await sel('range', 'div', 1);
prevented = await ev(pasteHtml(null, 'plain'));
check('plain paste left to Blink', prevented === false);
const fileJs = (name, size, extra = '') => `(async()=>{const f=T.file('${name}'); ${size ? `Object.defineProperty(f,'size',{value:${size}});` : ''} const dt=new DataTransfer(); dt.items.add(f); ${extra} const e=new ClipboardEvent('paste',{clipboardData:dt,bubbles:true,cancelable:true}); T.d().body.dispatchEvent(e); return e.defaultPrevented})()`;
await open('<div>ab</div>'); await sel('range', 'div', 1);
prevented = await ev(fileJs('shot.png'));
await sleep(100); await waitImg(); h = await html(); log('paste png', noSrc(h)); check('paste png prevented', prevented === true); has('paste png inserted', h, /<img[^>]*alt="shot"/);
await open('<div>ab</div>'); await sel('range', 'div', 1);
await ev(fileJs('big.png', 10 * 1024 * 1024 + 1)); await sleep(300); h = await html(); st = await state(); log('paste big note', st.note);
not('big not inserted', h, /<img/); check('note set', st.note === 'A pasted picture larger than 10 MB was not added.', st.note); check('note cleared', (await state()).note === '');
await open('<div>ab</div>'); await sel('range', 'div', 1);
await ev(fileJs('a.png', 0, `dt.setData('text/html','<b>with text</b>');`)); await sleep(100); h = await html(); log('png + html text -> html path', h); has('html wins when it has text', h, /with text/); not('no img', h, /<img/);

section('drop');
await open('<div>aaa</div><div>bbb</div>');
const where = await ev(`(()=>{const r=T.d().querySelectorAll('div')[1].getBoundingClientRect(); return [r.left+3, r.top+r.height/2]})()`);
const dropJs = (files, pt) => `(async()=>{const dt=new DataTransfer(); for (const [n,t] of ${JSON.stringify(files)}) { dt.items.add(T.file(n,t)); } const ov=new DragEvent('dragover',{dataTransfer:dt,bubbles:true,cancelable:true}); T.d().body.dispatchEvent(ov); const e=new DragEvent('drop',{dataTransfer:dt,clientX:${pt[0]},clientY:${pt[1]},bubbles:true,cancelable:true}); T.d().body.dispatchEvent(e); return [ov.defaultPrevented, e.defaultPrevented]})()`;
let dp = await ev(dropJs([['d.png', 'image/png']], where)); await sleep(100); await waitImg(); h = await html(); log('drop png', noSrc(h));
check('drop prevented', dp[0] && dp[1]); has('drop inserted in second block', h, /<div>aaa<\/div><div>[^]*<img[^>]*alt="d"[^>]*>[^]*<\/div>/);
await open('<div>aaa</div>');
dp = await ev(dropJs([['a.pdf', 'application/pdf']], where)); h = await html(); check('other file prevented, ignored', dp[1] && !/<img/.test(h), h);
dp = await ev(`(()=>{const dt=new DataTransfer(); dt.setData('text/plain','x'); const e=new DragEvent('drop',{dataTransfer:dt,bubbles:true,cancelable:true}); T.d().body.dispatchEvent(e); return e.defaultPrevented})()`);
check('text drop untouched', dp === false);
await open('<div>aaa</div>'); await sel('range', 'div', 1);
await ev(dropJs([['1.png', 'image/png'], ['2.png', 'image/png']], where)); await sleep(300); await waitImg(); h = await html(); log('drop two', noSrc(h)); check('two images', (h.match(/<img/g) || []).length === 2, h);

section('keys');
const key = async (k, code, vk, mods = 0) => { await c.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key: k, code, windowsVirtualKeyCode: vk, modifiers: mods }); await c.send('Input.dispatchKeyEvent', { type: 'keyUp', key: k, code, windowsVirtualKeyCode: vk, modifiers: mods }); await sleep(100); };
await open('<ul><li>one</li><li>two</li></ul>'); await call('ensure'); await ev(`frames[0].focus(); T.d().body.focus()`); await sel('range', 'li:nth-child(2)', 1);
await key('Tab', 'Tab', 9); h = await html(); log('tab in list', h); has('tab nests', h, /<ul>.*<ul>/s); check('read gives valid nesting', /<li>one<ul><li>two<\/li><\/ul><\/li>/.test(h), h); has('tab nests inside li', h, /<li>one<ul><li>two<\/li><\/ul><\/li>/);
await key('Tab', 'Tab', 9, 8); h = await html(); log('shift+tab in list', h); check('shift+tab outdents exactly', h === '<ul><li>one</li><li>two</li></ul>', h);
await key('Tab', 'Tab', 9); await call('exec', 'undo'); h = await html(); log('undo nesting', h); check('undo nesting', h === '<ul><li>one</li><li>two</li></ul>', h);
await call('exec', 'redo'); h = await html(); log('redo nesting', h); has('redo nesting', h, /<li>one<ul><li>two<\/li><\/ul><\/li>/);
await open('<div>text</div>'); await call('ensure'); await ev(`frames[0].focus(); T.d().body.focus()`); await sel('range', 'div', 2);
await key('Tab', 'Tab', 9); h = await html(); log('tab outside list', h); has('tab inserts tab', h, /<span style="white-space: ?pre;?">\t<\/span>/);
await key('Tab', 'Tab', 9, 8); check('shift+tab outside list left alone', (await html()) === h);

section('stamp');
await open('<div>ab</div>'); s0 = await state(); await sel('range', 'div', 1); await ev(`frames[0].focus(); T.d().body.focus()`);
await c.send('Input.insertText', { text: 'Z' }); await sleep(50); const s1 = await state(); log('stamps', [s0.stamp, s1.stamp]);
check('stamp same doc', s0.stamp[0] === s1.stamp[0]); check('version rises on typing', s1.stamp[1] > s0.stamp[1]);
check('typed', (await html()) === '<div>aZb</div>', await html());
const s2 = await state(); check('stamp stable when idle', s2.stamp[1] === s1.stamp[1]);

section('replace and restore');
const serialBefore = (await state()).stamp[0];
await open('<div>fresh</div>'); await call('ensure');
const s3 = await state(); check('new serial after replace', s3.stamp[0] !== serialBefore, JSON.stringify(s3.stamp));
await sel('all', 'div'); await call('exec', 'bold'); has('listeners reattached (command works)', await html(), /<b>fresh<\/b>/);
const pr = await ev(pasteHtml('<i>P</i>'));
check('paste listener reattached', pr === true);
await ev(`delete window.baaEd`); await ev(editorJs); check('reinstall', (await state()).ready === true);
await open('<div>hello</div>'); await sel('range', 'div', 0, 5); await call('ensure'); await sleep(100);
await ev(`T.d().getSelection().removeAllRanges()`); await call('exec', 'bold'); h = await html(); log('restore saved range', h); has('restore saved range', h, /<b>hello<\/b>/);

section('escaping');
const NASTY = `a'b"c\`d</script>e\\f\ng\${x}h&amp;<i>`;
const linkInfo = `(()=>{const a=T.d().querySelector('a'); return a && [a.getAttribute('href'), a.textContent, T.d().querySelectorAll('a,script,i').length]})()`;
await open('<div>hello world</div>'); await sel('range', 'div', 0, 5);
await call('link', NASTY, '');
h = await html(); log('link nasty href', h);
let a = await ev(linkInfo);
check('link href intact', a && a[0] === NASTY, JSON.stringify(a)); check('link only one element', a && a[2] === 1, JSON.stringify(a));
await open('<div>x</div>'); await sel('range', 'div', 1); await call('link', 'https://e.com/', NASTY);
a = await ev(linkInfo);
log('link nasty text', a); check('link text intact', a && a[1] === NASTY, JSON.stringify(a));
check('link text no extra elements', a && a[2] === 1);
await open('<div>x</div>'); await sel('range', 'div', 1); await call('insertImage', PNG, NASTY, null); await waitImg(); await call('image', 'alt', NASTY + NASTY);
const al = await ev(`(()=>{const i=T.d().querySelector('img'); return [i.getAttribute('alt'), T.d().querySelectorAll('img,script,i').length, i.attributes.length]})()`);
log('alt nasty', al); check('alt intact', al[0] === NASTY + NASTY && al[1] === 1, JSON.stringify(al));
await open('<div>hello</div>'); await sel('range', 'div', 0, 5);
const fam = `"O'Brien \\"Sans</script>\${x}", serif`;
await call('font', fam); h = await html(); log('font nasty', h);
const fv = await ev(`T.d().querySelector('span') && T.d().querySelector('span').style.fontFamily`);
check('font arrived', fv && fv.includes("O'Brien") && fv.includes('</script>') && fv.includes('${x}'), JSON.stringify(fv));
await open('<div>hello</div>'); await sel('range', 'div', 0, 5); await call('font', `a\`b'c"d;\n</script>\\`); check('broken font: nothing else changed', (await html()) === '<div>hello</div>', await html());
await open('<div>hello</div>'); await sel('range', 'div', 0, 5); await call('insertText', NASTY); h = await html(); check('insertText nasty', (await ev(`T.d().body.innerText`)).includes('a\'b"c`d</script>e\\f') && !/<script|<i>/.test(h), h);

section('owner look, data heads');
await call('look', 'font-family: Georgia, serif; font-size: 13pt');
await open('<div>plain</div>');
const lk = await ev(`[T.d().body.style.fontFamily, T.d().body.style.fontSize, T.d().body.style.margin]`);
log('look', lk); check('body takes the owner look', lk[0].includes('Georgia') && lk[1] === '13pt' && lk[2] === '12px 16px', JSON.stringify(lk));
await sel('range', 'div', 2); check('default font reads as ""', (await state()).font === '', JSON.stringify((await state()).font));
not('look not in content', await html(), /Georgia/);
const b64 = PNG.split(',')[1];
await open('<div>x</div>'); await sel('range', 'div', 1);
await call('insertHtml', `<img src="data:IMAGE/PNG;charset=utf-8;base64,${b64}" alt="a"><img src="data:image/svg+xml;base64,PHN2Zz4=" alt="s">`);
h = await html(); log('data heads', h.replace(b64, 'B64'));
check('a data head is normalised', h.includes(`src="data:image/png;base64,${b64}"`) && !/svg/.test(h), h.replace(b64, 'B64'));

c.close();
console.log(`\n${pass} passed, ${fails.length} failed`);
for (const f of fails) console.log('  - ' + f);
process.exit(fails.length ? 1 : 0);
