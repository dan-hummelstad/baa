(() => {
  const cfg = __CFG__;
  // First, before anything a page could see: these settings are this site's alone.
  if (location.hostname !== cfg.host || !document.documentElement) return;
  // A copy already in this document takes them.
  if (!document.dispatchEvent(new CustomEvent('__EVENT__', {cancelable: true, detail: cfg}))) return;
  if (!cfg.engine) return;

  const api = {};
  // Dark Reader fills `exports`, so it leaves no global. `chrome` is the stub it fetches
  // stylesheets through, kept off the page's own `window.chrome`.
  ((exports, module, chrome) => {
__LIB__
  })(api, {}, {});
  // As Dark Reader's background page fetches a stylesheet the page may not read.
  api.setFetchMethod(url => fetch(url, {cache: 'force-cache', credentials: 'omit'}));

  const root = document.documentElement;
  let dynamic = false;
  let stopDetector = () => {};

  // Under <html> until the parser has made <head>, as Dark Reader's own first style is.
  const place = node => {
    if (document.head) return document.head.append(node);
    root.append(node);
    const moved = new MutationObserver(() => {
      if (!document.head) return;
      moved.disconnect();
      if (node.isConnected) document.head.append(node);
    });
    moved.observe(root, {childList: true});
  };

  // inject/style.ts
  const setStyle = (css, mode) => {
    let style = document.getElementById('dark-reader-style');
    if (!style) {
      style = document.createElement('style');
      style.id = 'dark-reader-style';
      style.classList.add('darkreader');
      place(style);
    }
    root.setAttribute('data-darkreader-mode', mode);
    if (style.textContent !== css) style.textContent = css;
  };

  // inject/svg-filter.ts. Made again on each change, which also repaints.
  const setFilter = (matrix, reverse) => {
    document.getElementById('dark-reader-svg')?.remove();
    const NS = 'http://www.w3.org/2000/svg';
    const svg = document.createElementNS(NS, 'svg');
    svg.id = 'dark-reader-svg';
    svg.style.height = '0';
    svg.style.width = '0';
    for (const [id, values] of [['dark-reader-filter', matrix], ['dark-reader-reverse-filter', reverse]]) {
      const filter = document.createElementNS(NS, 'filter');
      filter.id = id;
      filter.style.colorInterpolationFilters = 'sRGB';
      // Without a region Chromium does not repaint content that changes under the filter (crbug.com/647437).
      for (const [name, value] of [['x', '0'], ['y', '0'], ['width', '99999'], ['height', '99999']]) filter.setAttribute(name, value);
      const colors = document.createElementNS(NS, 'feColorMatrix');
      colors.setAttribute('type', 'matrix');
      colors.setAttribute('values', values);
      filter.append(colors);
      svg.append(filter);
    }
    place(svg);
  };

  const clearStatic = () => {
    const style = document.getElementById('dark-reader-style');
    if (style) {
      style.remove();
      root.removeAttribute('data-darkreader-mode');
    }
    document.getElementById('dark-reader-svg')?.remove();
  };

  const clearDynamic = () => {
    if (dynamic) api.disable();
    dynamic = false;
  };

  const clear = () => {
    clearDynamic();
    clearStatic();
  };

  // inject/detector.ts
  // ponytail: reads rgb() and rgba() only, which is how Chromium serializes sRGB colours. A page
  // coloured in oklch() or color() counts as not dark and is recoloured. Upgrade: Dark Reader's parser.
  const parse = text => {
    const m = /^rgba?\(([\d.]+), ([\d.]+), ([\d.]+)(?:, ([\d.]+))?\)$/.exec(text);
    return m && {r: +m[1], g: +m[2], b: +m[3], a: m[4] === undefined ? 1 : +m[4]};
  };
  const lightness = c => (0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b) / 255;

  const looksDark = () => {
    const rootStyle = getComputedStyle(root);
    if (rootStyle.filter.includes('invert(1)') || rootStyle.colorScheme === 'dark') return true;
    const CELL = 256;
    const ROWS = 4;
    const stepX = Math.floor(innerWidth / Math.min(ROWS, Math.ceil(innerWidth / CELL)));
    const stepY = Math.floor(innerHeight / Math.min(ROWS, Math.ceil(innerHeight / CELL)));
    const seen = new Set();
    for (let y = Math.floor(stepY / 2); y < innerHeight; y += stepY) {
      for (let x = Math.floor(stepX / 2); x < innerWidth; x += stepX) {
        const element = document.elementFromPoint(x, y);
        if (!element || seen.has(element) || element.tagName.toLowerCase() === 'img') continue;
        seen.add(element);
        const style = element === root ? rootStyle : getComputedStyle(element);
        const background = parse(style.backgroundColor);
        if (!background) return false;
        // Dark Reader's own background: its styles were not off yet when this was read.
        if (background.r === 24 && background.g === 26 && background.b === 27) return false;
        if (background.a === 1) {
          if (lightness(background) > 0.6) return false;
        } else {
          const text = parse(style.color);
          if (!text || lightness(text) < 0.4) return false;
        }
      }
    }
    const rootColor = parse(rootStyle.backgroundColor);
    const bodyColor = document.body ? parse(getComputedStyle(document.body).backgroundColor) : {r: 0, g: 0, b: 0, a: 0};
    if (!rootColor || !bodyColor) return false;
    if (rootColor.a === 0 && bodyColor.a === 0) {
      const text = parse(rootStyle.color);
      if (text) return lightness(text) > 0.5;
    }
    const rootLightness = 1 - rootColor.a + rootColor.a * lightness(rootColor);
    return (1 - bodyColor.a) * rootLightness + bodyColor.a * lightness(bodyColor) < 0.5;
  };

  const check = found => {
    const scheme = document.querySelector('meta[name="color-scheme"]')?.content.toLowerCase();
    if (scheme === 'dark' || scheme === 'only dark') return found();
    if (scheme === 'light' || scheme === 'only light') return;
    if (root.classList.contains('dark') || document.body?.classList.contains('dark') || root.dataset.theme?.toLowerCase() === 'dark') return found();
    // By their elements: the library hides its sheets from `document.styleSheets` in the page's
    // world, which is this script's too.
    const ours = [...document.querySelectorAll('style.darkreader')]
      .map(style => style.sheet)
      .filter(Boolean)
      .concat([...document.adoptedStyleSheets].filter(sheet => sheet.cssRules[0]?.selectorText?.startsWith('#__darkreader')));
    ours.forEach(sheet => (sheet.disabled = true));
    const dark = looksDark();
    ours.forEach(sheet => (sheet.disabled = false));
    if (dark) found();
  };

  const styled = () =>
    document.querySelector('meta[name="color-scheme"]') ||
    root.style.backgroundColor ||
    document.body.style.backgroundColor ||
    [...document.styleSheets].some(sheet => sheet.ownerNode && !sheet.ownerNode.classList?.contains('darkreader'));

  const ready = () => {
    const body = document.body;
    return (
      !!body && body.scrollHeight >= 32 && body.clientHeight >= 32 && !!styled() &&
      [...body.children].some(child => !['SCRIPT', 'STYLE', 'LINK'].includes(child.tagName))
    );
  };

  const detectByHint = (hint, found) => {
    const selector = (hint.match || []).join(', ');
    if (!hint.target || !selector) return () => {};
    let forTarget;
    let forMatch;
    const stop = () => {
      forTarget?.disconnect();
      forMatch?.disconnect();
    };
    const watch = target => {
      const matched = () => {
        if (!target.matches(selector)) return false;
        stop();
        found();
        return true;
      };
      if (matched()) return;
      forMatch = new MutationObserver(matched);
      forMatch.observe(target, {attributes: true});
    };
    const target = document.querySelector(hint.target);
    if (target) {
      watch(target);
    } else {
      forTarget = new MutationObserver(() => {
        const target = document.querySelector(hint.target);
        if (!target) return;
        forTarget.disconnect();
        watch(target);
      });
      forTarget.observe(root, {childList: true, subtree: true});
    }
    return stop;
  };

  const detect = (hint, found) => {
    if (hint) {
      if (hint.noDarkTheme) return () => {};
      if (hint.systemTheme && matchMedia('(prefers-color-scheme: dark)').matches) {
        found();
        return () => {};
      }
      return detectByHint(hint, found);
    }
    if (ready()) {
      check(found);
      return () => {};
    }
    const stop = () => {
      observer.disconnect();
      document.removeEventListener('readystatechange', loaded);
    };
    const observer = new MutationObserver(() => {
      if (!ready()) return;
      stop();
      check(found);
    });
    const loaded = () => {
      if (document.readyState !== 'complete') return;
      stop();
      check(found);
    };
    observer.observe(root, {childList: true});
    if (document.readyState !== 'complete') document.addEventListener('readystatechange', loaded);
    return stop;
  };

  const apply = next => {
    stopDetector();
    stopDetector = () => {};
    if (next.engine === 'dynamic') {
      clearStatic();
      api.enable(next.theme, next.fix);
      dynamic = true;
    } else if (next.engine) {
      clearDynamic();
      if (next.matrix) setFilter(next.matrix, next.reverse);
      else document.getElementById('dark-reader-svg')?.remove();
      setStyle(next.css, next.engine === 'static' ? 'static' : 'filter');
    } else {
      return clear();
    }
    if (next.detect) stopDetector = detect(next.hint, clear);
  };

  document.addEventListener('__EVENT__', event => {
    const next = event.detail;
    if (!next || next.host !== location.hostname) return;
    event.preventDefault();
    apply(next);
  });
  apply(cfg);
})();
