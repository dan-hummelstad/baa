// What the page has at (x, y) of its view. `scale` is the window's, `max` the most bytes a
// picture may have.
async (x, y, scale, max) => {
  const zoom = devicePixelRatio / scale;
  x /= zoom;
  y /= zoom;
  let el = null;
  for (let root = document, next; root && (next = root.elementFromPoint(x, y)) && next !== el; root = next.shadowRoot) el = next;
  const link = el?.closest('a[href]');
  const picked = getSelection();
  const text = String(picked).trim();
  const under = (r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
  if (text && [...picked.getRangeAt(0).getClientRects()].some(under)) {
    // A right-click on a link selects its words: that is still the link.
    if (!link?.textContent.includes(text)) return { text };
  }
  const image = el?.closest('img');
  if (!image) return link ? { link: link.href, title: link.textContent.trim() } : null;
  const r = image.getBoundingClientRect();
  const found = {
    image: image.currentSrc,
    title: image.alt,
    box: [r.left / innerWidth, r.top / innerHeight, r.right / innerWidth, r.bottom / innerHeight],
  };
  try {
    const blob = await (await fetch(image.currentSrc)).blob();
    if (blob.size > max) return found;
    const url = await new Promise((done, failed) => {
      const reader = new FileReader();
      reader.onload = () => done(reader.result);
      reader.onerror = failed;
      reader.readAsDataURL(blob);
    });
    found.data = url.slice(url.indexOf(',') + 1);
  } catch {
    // Another site's picture, which a page may show and not read: `box` is what baa has of it.
  }
  return found;
}
