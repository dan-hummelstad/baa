(() => {
  if (window.baaEd) return;
  let serial = 0;

  const FRAME = "margin: 12px 16px; overflow-wrap: break-word";
  let look = "";
  const SIZES = [8, 9, 10, 10.5, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72];
  const BLOCK = "div,p,h1,h2,h3,h4,h5,h6,blockquote,pre,li,td,th";
  const HEX = /^#[0-9a-f]{6}$/i;
  const IMG_SRC = /^data:image\/(png|jpeg|gif|webp);base64,[A-Za-z0-9+/=]+$/;
  const MAX_FILE = 10 * 1024 * 1024;
  // Mail sends a data: picture only with exactly this head; other parameters (charset) go.
  const DATA_HEAD = /^data:(image\/(?:png|jpeg|gif|webp))(?:;[^;,]*)*?;base64,/i;
  const GREY = "#999999";
  const BLOCKS = {
    h1: ["h1", ""],
    h2: ["h2", ""],
    h3: ["h3", ""],
    quote: ["blockquote", "margin:0 0 0 0.8ex;border-left:2px solid #ccc;padding-left:1ex;color:#555555"],
    code: ["pre", "font-family:Menlo, Consolas, monospace;font-size:10pt;background-color:#f4f4f4;padding:6pt;white-space:pre-wrap"],
    title: ["p", "font-size:28pt;line-height:1.1;margin:0 0 6pt"],
    subtitle: ["p", "font-size:15pt;color:#595959;margin:0 0 6pt"],
  };
  const BLOCK_PROPS = ["font-size", "font-family", "line-height", "margin", "border-left", "padding", "padding-left", "color", "background-color", "white-space"];
  const MARKS = { bold: "bold", italic: "italic", underline: "underline", strike: "strikeThrough", sub: "subscript", sup: "superscript", ul: "insertUnorderedList", ol: "insertOrderedList" };
  const EXEC = new Set("bold italic underline strikeThrough subscript superscript insertUnorderedList insertOrderedList indent outdent undo redo insertHorizontalRule".split(" "));
  const ALIGN = { left: "justifyLeft", center: "justifyCenter", right: "justifyRight", justify: "justifyFull" };
  const DROP = new Set("script style link meta iframe frame frameset object embed applet form input button select textarea option base title noscript template svg math audio video source track canvas".split(" "));
  const STRIP_ATTRS = new Set(["class", "id", "srcset", "background", "action", "formaction", "poster", "lowsrc", "dynsrc", "ping", "xlink:href", "target"]);
  const FONT_SIZES = { 1: 8, 2: 10, 3: 12, 4: 14, 5: 18, 6: 24, 7: 36 };

  const doc = () => { try { return frames[0] && frames[0].document; } catch { return null; } };
  const st = () => doc().__baa;
  const css = (e) => doc().defaultView.getComputedStyle(e);
  const pt = (px) => Math.round(parseFloat(px) * 0.75 * 2) / 2;
  const opaque = (c) => { const n = c.match(/[\d.]+/g); return n.length < 4 || +n[3] === 1; };
  const toHex = (c) => "#" + c.match(/[\d.]+/g).slice(0, 3).map((v) => Math.round(+v).toString(16).padStart(2, "0")).join("");
  const clear = (c) => !c || c === "transparent" || /^rgba\(.*,\s*0\)$/.test(c);

  function el(tag, attrs = {}, ...kids) {
    const e = doc().createElement(tag);
    for (const k in attrs) e.setAttribute(k, attrs[k]);
    e.append(...kids);
    return e;
  }

  function ready(d) {
    return !!(d && d.body && d.body.isContentEditable);
  }

  function ensure() {
    const d = doc();
    if (!ready(d)) return false;
    if (!d.__baa) setup(d);
    return true;
  }

  function setup(d) {
    const s = (d.__baa = { version: 0, serial: ++serial, range: null, painter: null, note: "" });
    d.body.style.cssText = `${FRAME}; ${look}`;
    d.execCommand("defaultParagraphSeparator", false, "div");
    new MutationObserver(() => s.version++).observe(d.body, { childList: true, subtree: true, characterData: true, attributes: true });
    d.addEventListener("selectionchange", () => {
      const r = selRange(d);
      if (r) s.range = r.cloneRange();
    });
    d.addEventListener("keydown", onKey);
    d.addEventListener("mousedown", onImageClick);
    d.addEventListener("click", onImageClick);
    d.addEventListener("mouseup", () => {
      const r = selRange(d);
      if (s.painter && r && !r.collapsed) { painterApply(); normalise(); }
    });
    d.addEventListener("paste", onPaste);
    d.addEventListener("dragover", (e) => hasFiles(e) && e.preventDefault());
    d.addEventListener("drop", onDrop);
  }

  function selRange(d) {
    const sel = d.getSelection();
    if (sel.rangeCount && d.body.contains(sel.anchorNode) && d.body.contains(sel.focusNode)) return sel.getRangeAt(0);
    return null;
  }

  const range = () => selRange(doc());

  function select(range) {
    const sel = doc().getSelection();
    sel.removeAllRanges();
    sel.addRange(range);
  }

  function selectNode(n) {
    const r = doc().createRange();
    r.selectNode(n);
    select(r);
  }

  function caretIn(n) {
    const r = doc().createRange();
    r.setStart(n, 0);
    r.collapse(true);
    select(r);
  }

  function restore() {
    const d = doc(), s = st();
    if (!selRange(d) && s.range) select(s.range);
    frames[0].focus();
    d.body.focus();
  }

  function startEl() {
    const r = range() || st().range;
    if (!r) return null;
    let n = r.startContainer;
    if (n.nodeType === 1 && !r.collapsed && n.childNodes[r.startOffset]) n = n.childNodes[r.startOffset];
    return n.nodeType === 1 ? n : n.parentElement;
  }

  function blocks() {
    const d = doc();
    const start = startEl();
    if (start && !start.closest(BLOCK)) d.execCommand("formatBlock", false, "div");
    const r = range();
    if (!r) return [];
    return [...d.body.querySelectorAll(BLOCK)].filter((b) => r.intersectsNode(b) && !b.querySelector(BLOCK));
  }

  // styleWithCSS is a document-wide switch that sticks, so every command sets it.
  function x(name, value, withCss = false) {
    const d = doc();
    d.execCommand("styleWithCSS", false, withCss);
    return d.execCommand(name, false, value);
  }

  function fixStyle(e) {
    const text = e.getAttribute("style");
    const decls = text.split(";").map((s) => s.trim()).filter((s) => s && !/rgba\(\s*0,\s*0,\s*0,\s*0\s*\)/.test(s));
    const fixed = decls.map((s) => s
      .replace(/rgba?\([^)]*\)/g, (c) => (opaque(c) ? toHex(c) : c))
      .replace(/^(font-size\s*:\s*)([\d.]+)px$/i, (_, p, n) => `${p}${pt(n)}pt`));
    if (!fixed.length) return e.removeAttribute("style");
    const out = fixed.join("; ") + ";";
    if (out !== text) e.setAttribute("style", out);
  }

  function fontToSpan(f) {
    const props = [];
    if (f.getAttribute("face")) props.push(`font-family:${f.getAttribute("face")}`);
    if (f.getAttribute("size") in FONT_SIZES) props.push(`font-size:${FONT_SIZES[f.getAttribute("size")]}pt`);
    if (f.getAttribute("color")) props.push(`color:${f.getAttribute("color")}`);
    const span = el("span", f.getAttribute("style") || props.length ? { style: [f.getAttribute("style"), ...props].filter(Boolean).join(";") } : {});
    span.append(...f.childNodes);
    f.replaceWith(span);
  }

  // insertHTML copies the destination's 11pt onto the fragment's elements; it is redundant there.
  function dropRedundantSize(e) {
    const p = e.parentElement;
    if (e.style.fontSize && p && css(p).fontSize === css(e).fontSize) e.style.removeProperty("font-size");
  }

  // Blink's indent puts a list straight inside a list, which is not valid HTML. Only the output
  // is fixed: Blink's own outdent mangles the list if the live DOM is changed to the valid form.
  function nestList(l) {
    const before = l.previousElementSibling;
    if (before && before.localName === "li") return before.append(l);
    const li = el("li", { style: "list-style-type:none" });
    l.replaceWith(li);
    li.append(l);
  }

  function normalise() {
    const b = doc().body;
    b.querySelectorAll("font").forEach(fontToSpan);
    b.querySelectorAll("[style]").forEach((e) => { dropRedundantSize(e); fixStyle(e); });
    b.querySelectorAll("span").forEach((s) => { if (!s.attributes.length) s.replaceWith(...s.childNodes); });
  }

  const cmd = (f) => (...a) => {
    if (!ensure()) return;
    restore();
    const out = f(...a);
    normalise();
    return out;
  };

  function exec(name) {
    if (EXEC.has(name)) x(name, "");
  }

  function align(a) {
    if (Object.hasOwn(ALIGN, a)) x(ALIGN[a], "", true);
  }

  function kindOf(e) {
    const b = e && e.closest("h1,h2,h3,blockquote,pre,p");
    if (!b || !doc().body.contains(b)) return "normal";
    const t = b.localName;
    if (/^h[123]$/.test(t)) return t;
    if (t === "pre") return "code";
    if (t === "blockquote") return b.style.borderLeftStyle === "solid" ? "quote" : "normal";
    if (b.style.fontSize === "28pt") return "title";
    return b.style.fontSize === "15pt" ? "subtitle" : "normal";
  }

  function dropStyle(b) {
    BLOCK_PROPS.forEach((p) => b.style.removeProperty(p));
    if (!b.getAttribute("style")) b.removeAttribute("style");
  }

  function block(style) {
    if (style !== "normal" && !Object.hasOwn(BLOCKS, style)) return;
    const was = kindOf(startEl());
    if (was === style) style = "normal";
    const [tag, props] = BLOCKS[style] || ["div", ""];
    const made = [];
    // One formatBlock over several blocks would merge them into one element joined by <br>.
    for (const b of blocks()) {
      const r = doc().createRange();
      r.selectNodeContents(b);
      select(r);
      x("formatBlock", tag);
      const m = startEl().closest(tag);
      if (!m) continue;
      if (was !== "normal") dropStyle(m);
      if (props) m.style.cssText += ";" + props;
      made.push(m);
    }
    if (!made.length) return;
    const whole = doc().createRange();
    whole.setStart(made[0], 0);
    whole.setEnd(made.at(-1), made.at(-1).childNodes.length);
    select(whole);
  }

  // Blink reports a CSS-mode font size of 7 as xxx-large; that keyword marks the spans just made.
  function size(n) {
    if (typeof n !== "number" || !(n > 0 && n <= 400)) return;
    const marked = () => [...doc().body.querySelectorAll("[style]")].filter((e) => /xxx-large/.test(e.style.fontSize));
    const old = new Set(marked());
    x("fontSize", "7", true);
    for (const e of marked()) if (!old.has(e)) e.style.fontSize = n + "pt";
  }

  // Removing a property inside the selection only: apply a sentinel so Blink splits the spans
  // at the selection edges, then delete the sentinel. A value inherited from an enclosing
  // span outside the selection stays; Blink has no way to cut that one.
  function remove(command, prop, sentinel) {
    const probe = doc().createElement("i");
    probe.style[prop] = sentinel;
    x(command, sentinel, true);
    for (const e of doc().body.querySelectorAll("[style]")) {
      if (e.style[prop] === probe.style[prop]) e.style[prop] = "";
    }
  }

  function font(stack) {
    if (stack === null) return remove("fontName", "fontFamily", "baa-none");
    if (typeof stack === "string" && CSS.supports("font-family", stack)) x("fontName", stack, true);
  }

  function grow(step) {
    const e = startEl();
    if (!e || (step !== 1 && step !== -1)) return;
    const cur = pt(css(e).fontSize);
    const next = step > 0 ? SIZES.find((s) => s > cur) : [...SIZES].reverse().find((s) => s < cur);
    if (next) size(next);
  }

  function color(hex) {
    if (hex === null) return remove("foreColor", "color", "#010203");
    if (HEX.test(hex)) x("foreColor", hex, true);
  }

  function highlight(hex) {
    if (hex === null) return remove("hiliteColor", "backgroundColor", "#010203");
    if (HEX.test(hex)) x("hiliteColor", hex, true);
  }

  function selectedElements() {
    const r = range();
    return r ? [...doc().body.querySelectorAll("[style]")].filter((e) => r.intersectsNode(e)) : [];
  }

  function reset() {
    x("removeFormat");
    for (const e of selectedElements()) {
      for (const p of ["font-family", "font-size", "color", "background-color"]) e.style.removeProperty(p);
    }
    const kind = kindOf(startEl());
    if (kind !== "normal") block("normal");
  }

  function upper(s) { return s.toUpperCase(); }
  function lower(s) { return s.toLowerCase(); }

  function caseWalker(mode) {
    if (mode === "lower") return lower;
    if (mode === "upper") return upper;
    let start = true, stop = false;
    return (text) => [...text].map((ch) => {
      if (/\s/.test(ch)) {
        if (mode === "words" || stop) { start = true; stop = false; }
        return ch;
      }
      if (mode === "sentence" && /[.!?]/.test(ch)) { stop = true; return ch; }
      const out = mode === "words" ? (start ? upper(ch) : ch) : (start ? upper(ch) : lower(ch));
      start = false;
      stop = false;
      return out;
    }).join("");
  }

  function changeCase(mode) {
    if (!["lower", "upper", "words", "sentence"].includes(mode)) return;
    const r = range();
    if (!r || r.collapsed) return;
    const d = doc();
    const holder = el("div", {}, r.cloneContents());
    const convert = caseWalker(mode);
    const walk = d.createTreeWalker(holder, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) n.data = convert(n.data);
    const start = r.cloneRange();
    start.collapse(true);
    d.execCommand("insertHTML", false, holder.innerHTML);
    const end = range();
    if (!end) return;
    const again = d.createRange();
    again.setStart(start.startContainer, start.startOffset);
    again.setEnd(end.endContainer, end.endOffset);
    select(again);
  }

  function setOnBlocks(prop, value) {
    blocks().forEach((b) => b.style.setProperty(prop, value));
  }

  function lineHeight(v) {
    if (["1", "1.15", "1.5", "2"].includes(v)) setOnBlocks("line-height", v);
  }

  function spacing(n) {
    if ([0, 6, 12].includes(n)) blocks().forEach((b) => { b.style.marginTop = "0"; b.style.marginBottom = n + "pt"; });
  }

  function dir(d) {
    if (d === "ltr" || d === "rtl") blocks().forEach((b) => b.setAttribute("dir", d));
  }

  function highlightAt(e) {
    const body = doc().body;
    for (; e && e !== body; e = e.parentElement) {
      const c = css(e);
      if (c.display === "inline" && !clear(c.backgroundColor)) return toHex(c.backgroundColor);
    }
    return "";
  }

  function painter() {
    const s = st();
    if (s.painter) { s.painter = null; return; }
    const d = doc(), e = startEl() || d.body, c = css(e), base = css(d.body);
    s.painter = {
      marks: ["bold", "italic", "underline", "strikeThrough"].filter((m) => d.queryCommandState(m)),
      font: c.fontFamily !== base.fontFamily ? c.fontFamily : null,
      size: c.fontSize !== base.fontSize ? pt(c.fontSize) : null,
      color: c.color !== base.color ? toHex(c.color) : null,
      highlight: highlightAt(e) || null,
    };
  }

  function painterApply() {
    const s = st(), p = s.painter;
    if (!p) return;
    s.painter = null;
    x("removeFormat");
    p.marks.forEach((m) => x(m));
    if (p.font) font(p.font);
    if (p.size) size(p.size);
    if (p.color) color(p.color);
    if (p.highlight) highlight(p.highlight);
  }

  function link(href, text) {
    if (typeof href !== "string") return;
    text = typeof text === "string" ? text : "";
    const d = doc(), r = range(), e = startEl();
    const a = e && e.closest("a[href]");
    if (a) {
      a.setAttribute("href", href);
      if (text && text !== a.textContent) a.textContent = text;
    } else if (r && !r.collapsed && (!text || text === r.toString())) {
      x("createLink", href);
    } else {
      const created = el("a", { href }, text || href);
      d.execCommand("insertHTML", false, created.outerHTML);
    }
  }

  function unlink() {
    const e = startEl(), a = e && e.closest("a[href]");
    if (!a) return;
    selectNode(a);
    x("unlink");
  }

  function selectedImg() {
    const r = range();
    if (!r || r.startContainer !== r.endContainer || r.endOffset - r.startOffset !== 1) return null;
    const n = r.startContainer.childNodes[r.startOffset];
    return n && n.localName === "img" ? n : null;
  }

  const avail = () => doc().body.clientWidth;

  function setSize(img, w) {
    img.setAttribute("width", w);
    img.setAttribute("height", Math.max(1, Math.round((w * img.naturalHeight) / img.naturalWidth)));
    img.style.removeProperty("width");
    img.style.removeProperty("height");
    if (!img.getAttribute("style")) img.removeAttribute("style");
  }

  function whenLoaded(img, f) {
    if (img.complete && img.naturalWidth) f();
    else img.addEventListener("load", f, { once: true });
  }

  function placeCaret([px, py]) {
    const r = doc().caretRangeFromPoint(px, py);
    if (r && doc().body.contains(r.startContainer)) select(r);
  }

  function insertImage(src, alt, at) {
    if (typeof src !== "string" || !IMG_SRC.test(src)) return;
    const d = doc();
    if (Array.isArray(at)) placeCaret(at);
    else if (selectedImg()) d.getSelection().collapseToEnd();
    const old = new Set(d.body.querySelectorAll("img"));
    d.execCommand("insertHTML", false, el("img", { src, alt: typeof alt === "string" ? alt : "" }).outerHTML);
    const img = [...d.body.querySelectorAll("img")].find((i) => !old.has(i));
    if (!img) return;
    selectNode(img);
    whenLoaded(img, () => setSize(img, Math.min(img.naturalWidth, avail() || img.naturalWidth)));
  }

  function image(op, value) {
    const img = selectedImg();
    if (!img) return;
    if (op === "width") {
      const nw = img.naturalWidth;
      const w = { small: 240, medium: 480, original: nw, fit: Math.min(nw, avail() || nw) }[value] ?? value;
      if (typeof w === "number" && w > 0 && nw) setSize(img, Math.round(w));
    } else if (op === "alt") {
      if (typeof value === "string") img.setAttribute("alt", value);
    } else if (op === "align") {
      imageAlign(img, value);
    } else if (op === "remove") {
      selectNode(img);
      x("delete");
    }
  }

  function imageAlign(img, value) {
    if (!["inline", "left", "right", "center"].includes(value)) return;
    img.removeAttribute("align");
    for (const p of ["float", "display", "margin"]) img.style.removeProperty(p);
    if (value === "center") {
      img.style.cssText += ";display:block;margin:0 auto";
    } else if (value !== "inline") {
      img.setAttribute("align", value);
      img.style.cssText += `;float:${value};margin:${value === "left" ? "0 8px 4px 0" : "0 0 4px 8px"}`;
    }
    if (!img.getAttribute("style")) img.removeAttribute("style");
  }

  function imageAlignOf(img) {
    if (img.style.cssFloat === "left" || img.style.cssFloat === "right") return img.style.cssFloat;
    return img.style.display === "block" && img.style.marginLeft === "auto" ? "center" : "inline";
  }

  const cellStyle = `border:1px solid ${GREY};padding:6px;min-width:48px`;

  function cell(tag, style) {
    return el(tag, style ? { style } : {}, doc().createElement("br"));
  }

  function newTables(before) {
    return [...doc().body.querySelectorAll("table")].filter((t) => !before.has(t));
  }

  function table(rows, cols) {
    const ok = (n) => Number.isInteger(n) && n >= 1 && n <= 50;
    if (!ok(rows) || !ok(cols)) return;
    const t = el("table", { border: "1", cellpadding: "6", cellspacing: "0", style: `border-collapse:collapse;border:1px solid ${GREY}` });
    for (let r = 0; r < rows; r++) {
      const tr = el("tr");
      for (let c = 0; c < cols; c++) tr.append(cell("td", cellStyle));
      t.append(tr);
    }
    const before = new Set(doc().body.querySelectorAll("table"));
    doc().execCommand("insertHTML", false, t.outerHTML + "<div><br></div>");
    const made = newTables(before)[0];
    if (made) caretIn(made.rows[0].cells[0]);
  }

  // Blink has no table commands. Editing a copy and putting it back with insertHTML keeps every
  // table operation one undo step.
  function replaceTable(t, edit) {
    const copy = t.cloneNode(true);
    const [r, c] = edit(copy);
    const before = new Set(doc().body.querySelectorAll("table"));
    selectNode(t);
    doc().execCommand("insertHTML", false, copy.outerHTML);
    const made = newTables(before)[0];
    if (!made) return;
    const row = made.rows[Math.min(r, made.rows.length - 1)];
    caretIn(row.cells[Math.min(c, row.cells.length - 1)]);
  }

  function blankRow(row) {
    return el("tr", {}, ...[...row.cells].map((c) => cell("td", c.getAttribute("style"))));
  }

  function blankCell(c) {
    return cell(c.localName, c.getAttribute("style"));
  }

  function retag(c, tag) {
    const n = el(tag);
    for (const a of c.attributes) n.setAttribute(a.name, a.value);
    n.append(...c.childNodes);
    c.replaceWith(n);
  }

  function toggleBorders(t) {
    const on = t.getAttribute("border") !== "0";
    t.setAttribute("border", on ? "0" : "1");
    for (const e of [t, ...t.querySelectorAll("td,th")]) {
      if (on) e.style.removeProperty("border");
      else e.style.border = `1px solid ${GREY}`;
      if (!e.getAttribute("style")) e.removeAttribute("style");
    }
  }

  const TABLE_OPS = {
    rowAbove: (t, r, c) => { t.rows[r].before(blankRow(t.rows[r])); return [r, c]; },
    rowBelow: (t, r, c) => { t.rows[r].after(blankRow(t.rows[r])); return [r + 1, c]; },
    colLeft: (t, r, c) => { for (const row of t.rows) row.cells[c].before(blankCell(row.cells[c])); return [r, c]; },
    colRight: (t, r, c) => { for (const row of t.rows) row.cells[c].after(blankCell(row.cells[c])); return [r, c + 1]; },
    delRow: (t, r, c) => { t.rows[r].remove(); return [r, c]; },
    delCol: (t, r, c) => { for (const row of t.rows) row.cells[c].remove(); return [r, c]; },
    header: (t, r, c) => {
      const th = t.rows[0].cells[0].localName === "th";
      [...t.rows[0].cells].forEach((e) => retag(e, th ? "td" : "th"));
      return [r, c];
    },
    borders: (t, r, c) => { toggleBorders(t); return [r, c]; },
  };

  function tableOp(op) {
    const e = startEl(), c = e && e.closest("td,th"), t = c && c.closest("table");
    if (!t) return;
    const r = c.parentElement.rowIndex, i = c.cellIndex;
    const last = (op === "delRow" && t.rows.length === 1) || (op === "delCol" && t.rows[0].cells.length === 1);
    if (op === "delTable" || last) {
      selectNode(t);
      x("delete");
    } else if (Object.hasOwn(TABLE_OPS, op)) {
      replaceTable(t, (copy) => TABLE_OPS[op](copy, r, i));
    }
  }

  function cellColor(hex) {
    const r = range();
    if (!r || (hex !== null && !HEX.test(hex))) return;
    for (const c of doc().body.querySelectorAll("td,th")) {
      if (!r.intersectsNode(c)) continue;
      if (hex === null) { c.style.removeProperty("background-color"); c.removeAttribute("bgcolor"); }
      else { c.style.backgroundColor = hex; c.setAttribute("bgcolor", hex); }
    }
  }

  function insertText(text) {
    if (typeof text === "string") x("insertText", text);
  }

  function safeUrl(v, protocols) {
    try { return protocols.includes(new URL(v).protocol); } catch { return false; }
  }

  function cleanStyle(e) {
    const s = e.style;
    for (const p of [...s]) {
      if (/url\(|expression\(|position|behavior|-moz-binding/i.test(`${p}:${s.getPropertyValue(p)}`)) s.removeProperty(p);
    }
    if (s.length) e.setAttribute("style", s.cssText);
    else e.removeAttribute("style");
  }

  function cleanElement(e) {
    const tag = e.localName;
    if (DROP.has(tag)) return e.remove();
    if (tag.includes(":")) return e.replaceWith(...e.childNodes);
    if (tag === "img") e.setAttribute("src", (e.getAttribute("src") || "").replace(DATA_HEAD, (_, type) => `data:${type.toLowerCase()};base64,`));
    if (tag === "img" && !IMG_SRC.test(e.getAttribute("src") || "") && !safeUrl(e.getAttribute("src") || "", ["http:", "https:"])) return e.remove();
    for (const a of [...e.attributes]) {
      const n = a.name.toLowerCase();
      const bad = n.startsWith("on") || n.startsWith("data-") || STRIP_ATTRS.has(n)
        || (n === "href" && !(tag === "a" && safeUrl(a.value, ["http:", "https:", "mailto:"])))
        || (n === "src" && tag !== "img");
      if (bad) e.removeAttribute(a.name);
    }
    if (e.hasAttribute("style")) cleanStyle(e);
  }

  function clean(html) {
    const body = new DOMParser().parseFromString(html, "text/html").body;
    // A node iterator, not a tree walker: a walker stops at the first node removed under it.
    const comments = body.ownerDocument.createNodeIterator(body, NodeFilter.SHOW_COMMENT);
    for (let c = comments.nextNode(); c; c = comments.nextNode()) c.remove();
    for (const e of [...body.querySelectorAll("*")]) if (body.contains(e)) cleanElement(e);
    return body.innerHTML;
  }

  function insertHtml(html) {
    if (typeof html === "string") doc().execCommand("insertHTML", false, clean(html));
  }

  const imageFiles = (dt) => [...dt.files].filter((f) => /^image\/(png|jpeg|gif|webp)$/.test(f.type));
  const hasFiles = (e) => !!e.dataTransfer && [...e.dataTransfer.types].includes("Files");

  const readFile = (f) => new Promise((resolve) => {
    const r = new FileReader();
    r.onload = () => resolve(r.result);
    r.onerror = () => resolve(null);
    r.readAsDataURL(f);
  });

  async function addFiles(files, at) {
    for (const f of files) {
      if (f.size > MAX_FILE) {
        const d = doc();
        if (d && d.__baa) d.__baa.note = "A pasted picture larger than 10 MB was not added.";
        continue;
      }
      const src = await readFile(f);
      if (src) api.insertImage(src, f.name.replace(/\.[^.]*$/, ""), at);
      at = null;
    }
  }

  function hasText(html) {
    return new DOMParser().parseFromString(html, "text/html").body.textContent.trim() !== "";
  }

  function onPaste(e) {
    const dt = e.clipboardData;
    if (!dt) return;
    const files = imageFiles(dt), html = dt.getData("text/html");
    if (files.length && !hasText(html)) {
      e.preventDefault();
      addFiles(files, null);
    } else if (html) {
      e.preventDefault();
      insertHtml(html);
      normalise();
    }
  }

  function onDrop(e) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    addFiles(imageFiles(e.dataTransfer), [e.clientX, e.clientY]);
  }

  function onImageClick(e) {
    if (e.target && e.target.localName === "img" && doc().body.contains(e.target)) selectNode(e.target);
  }

  function onKey(e) {
    if (e.key !== "Tab" || e.ctrlKey || e.metaKey || e.altKey) return;
    const inList = !!(startEl() && startEl().closest("li"));
    if (inList) x(e.shiftKey ? "outdent" : "indent");
    else if (!e.shiftKey) doc().execCommand("insertHTML", false, el("span", { style: "white-space:pre" }, "\t").outerHTML);
    else return;
    e.preventDefault();
    normalise();
  }

  function flags(d, e) {
    const b = e.closest(BLOCK) || d.body, c = css(b);
    const on = Object.keys(MARKS).filter((k) => d.queryCommandState(MARKS[k]));
    const rtl = c.direction === "rtl";
    const ta = { start: rtl ? "right" : "left", end: rtl ? "left" : "right", "-webkit-center": "center" }[c.textAlign] || c.textAlign;
    on.push(["left", "center", "right", "justify"].includes(ta) ? ta : "left", c.direction, kindOf(e));
    if (["1", "1.15", "1.5", "2"].includes(b.style.lineHeight)) on.push("line:" + b.style.lineHeight);
    const m = b.style.marginBottom;
    const gap = m === "0px" ? 0 : m.endsWith("pt") ? parseFloat(m) : NaN;
    if ([0, 6, 12].includes(gap)) on.push("space:" + gap);
    return on;
  }

  function state() {
    if (!ensure()) return { ready: false };
    const d = doc(), s = st(), e = startEl() || d.body, c = css(e), a = e.closest("a[href]");
    const t = e.closest("td,th") && e.closest("table"), img = selectedImg(), note = s.note;
    s.note = "";
    return {
      ready: true,
      stamp: [s.serial, s.version],
      on: s.painter ? [...flags(d, e), "painter"] : flags(d, e),
      text: d.getSelection().toString().slice(0, 500),
      font: c.fontFamily === css(d.body).fontFamily ? "" : c.fontFamily.split(",")[0].trim().replace(/^["']|["']$/g, ""),
      size: pt(c.fontSize),
      color: toHex(c.color),
      highlight: highlightAt(e),
      link: a ? { href: a.getAttribute("href"), text: a.textContent } : null,
      image: img ? { alt: img.getAttribute("alt") || "", width: img.width, height: img.height, natural: [img.naturalWidth, img.naturalHeight], align: imageAlignOf(img) } : null,
      table: t ? { rows: t.rows.length, cols: t.rows[0].cells.length, header: t.rows[0].cells[0].localName === "th", borders: t.getAttribute("border") !== "0" } : null,
      undo: d.queryCommandEnabled("undo"),
      redo: d.queryCommandEnabled("redo"),
      painter: !!s.painter,
      note,
    };
  }

  function read() {
    const d = doc();
    if (ensure()) normalise();
    const b = d && d.body;
    if (!b) return { html: "", text: "" };
    const copy = b.cloneNode(true);
    copy.querySelectorAll("ul>ul,ul>ol,ol>ul,ol>ol").forEach(nestList);
    return { html: copy.innerHTML, text: b.innerText };
  }

  const api = {
    ensure,
    look: (style) => { look = String(style); },
    state,
    read,
    exec: cmd(exec),
    align: cmd(align),
    block: cmd(block),
    font: cmd(font),
    size: cmd(size),
    grow: cmd(grow),
    color: cmd(color),
    highlight: cmd(highlight),
    clear: cmd(reset),
    changeCase: cmd(changeCase),
    lineHeight: cmd(lineHeight),
    spacing: cmd(spacing),
    dir: cmd(dir),
    painter: cmd(painter),
    painterApply: cmd(painterApply),
    link: cmd(link),
    unlink: cmd(unlink),
    insertImage: cmd(insertImage),
    image: cmd(image),
    table: cmd(table),
    tableOp: cmd(tableOp),
    cellColor: cmd(cellColor),
    insertText: cmd(insertText),
    insertHtml: cmd(insertHtml),
  };
  window.baaEd = api;
})();
