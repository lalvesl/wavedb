// Slide viewer: one 1920x1080 section at a time, scaled to fit the window.
// Plain JS, no libraries. Loaded at the end of <body>.
(function () {
  'use strict';

  var W = 1920, H = 1080;

  // ---------- <x-icon> ----------

  var ICONS = {
    Key: '<circle cx="7.5" cy="15.5" r="4.5"/><path d="M10.7 12.3 21 2M16 7l3 3M14 9l3 3"/>',
    Activity: '<polyline points="22 12 18 12 15 21 9 3 6 12 2 12"/>',
    Link: '<path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7l-1.7 1.7"/><path d="M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7l1.7-1.7"/>',
    Code: '<polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/>',
    Tool: '<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.8-3.8a6 6 0 0 1-7.9 7.9l-6.9 6.9a2.1 2.1 0 0 1-3-3l6.9-6.9a6 6 0 0 1 7.9-7.9z"/>',
    Cloud: '<path d="M18 10h-1.3A8 8 0 1 0 9 20h9a5 5 0 0 0 0-10z"/>',
    Clock: '<circle cx="12" cy="12" r="10"/><polyline points="12 6 12 12 16 14"/>',
    Database: '<ellipse cx="12" cy="5" rx="9" ry="3"/><path d="M21 12c0 1.7-4 3-9 3s-9-1.3-9-3"/><path d="M3 5v14c0 1.7 4 3 9 3s9-1.3 9-3V5"/>',
    Users: '<path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M23 21v-2a4 4 0 0 0-3-3.9"/><path d="M16 3.1a4 4 0 0 1 0 7.8"/>',
    Home: '<path d="M3 9l9-7 9 7v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><polyline points="9 22 9 12 15 12 15 22"/>'
  };

  class XIcon extends HTMLElement {
    connectedCallback() {
      var body = ICONS[this.getAttribute('name')] || '<rect x="4" y="4" width="16" height="16" rx="2"/>';
      this.innerHTML = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" ' +
        'stroke-width="2" stroke-linecap="round" stroke-linejoin="round">' + body + '</svg>';
    }
  }

  // ---------- <x-connector> ----------
  // Coordinate form: x1 y1 x2 y2 (px, in the positioned parent).
  // Flow form: no coordinates, sized by its own width/height.
  // Colour from CSS `color`, stroke width from CSS `border-width`.

  var SVGNS = 'http://www.w3.org/2000/svg';

  class XConnector extends HTMLElement {
    connectedCallback() {
      // Read the stroke width once (the stylesheet gives the element a solid,
      // transparent border so the computed value is not 0), then drop the border.
      if (this._sw === undefined) {
        var w = parseFloat(getComputedStyle(this).borderTopWidth);
        this._sw = w > 0 ? w : 2;
        this.style.setProperty('border', '0', 'important');
      }
      this.draw();
    }

    // Called again when a slide is shown: sizes are only measurable then.
    draw() {
      var sw = this._sw || 2;
      var x1, y1, x2, y2;
      if (this.hasAttribute('x1')) {
        x1 = +this.getAttribute('x1'); y1 = +this.getAttribute('y1');
        x2 = +this.getAttribute('x2'); y2 = +this.getAttribute('y2');
      } else {
        var w = this.offsetWidth, h = this.offsetHeight;
        if (w === 0 && h === 0) { return; }
        x1 = 0; y1 = 0;
        if (w >= h) { x2 = w; y2 = 0; } else { x2 = 0; y2 = h; }
      }
      var head = this.getAttribute('head') || 'end';
      var dx = x2 - x1, dy = y2 - y1;
      var len = Math.hypot(dx, dy);
      if (len === 0) { return; }
      var ux = dx / len, uy = dy / len;
      var hl = Math.min(len / 2, Math.max(10, sw * 3.5)); // head length
      var hw = hl * 0.45;                                   // head half width
      var sx = x1, sy = y1, ex = x2, ey = y2;
      var heads = '';
      if (head === 'end' || head === 'both') {
        ex = x2 - ux * hl; ey = y2 - uy * hl;
        heads += tri(x2, y2, ux, uy, hl, hw);
      }
      if (head === 'start' || head === 'both') {
        sx = x1 + ux * hl; sy = y1 + uy * hl;
        heads += tri(x1, y1, -ux, -uy, hl, hw);
      }
      var svg = this.querySelector('svg');
      if (!svg) {
        svg = document.createElementNS(SVGNS, 'svg');
        this.appendChild(svg);
      }
      svg.setAttribute('width', '1');
      svg.setAttribute('height', '1');
      svg.innerHTML = '<g fill="currentColor" stroke="currentColor">' +
        '<line x1="' + sx + '" y1="' + sy + '" x2="' + ex + '" y2="' + ey + '" ' +
        'stroke-width="' + sw + '" stroke-linecap="butt"/>' +
        heads.replace(/<polygon /g, '<polygon stroke-width="0" ') + '</g>';
    }
  }

  // Triangle with its tip at (x, y) pointing along (ux, uy).
  function tri(x, y, ux, uy, hl, hw) {
    var bx = x - ux * hl, by = y - uy * hl;
    var px = -uy * hw, py = ux * hw;
    return '<polygon points="' + x + ',' + y + ' ' + (bx + px) + ',' + (by + py) +
      ' ' + (bx - px) + ',' + (by - py) + '"/>';
  }

  customElements.define('x-icon', XIcon);
  customElements.define('x-connector', XConnector);

  // ---------- count-up ----------

  var counting = [];

  function stopCounting() {
    counting.forEach(function (c) { cancelAnimationFrame(c.raf); c.el.innerHTML = c.html; });
    counting = [];
  }

  // Splits "~4,5 MB" into prefix "~", number "4,5", suffix " MB".
  function parseNumber(text) {
    var m = /^(\D*?)(\d[\d.,]*\d|\d)([\s\S]*)$/.exec(text);
    if (!m) { return null; }
    var raw = m[2], dec = '', thou = '', decimals = 0, intPart = raw;
    var last = Math.max(raw.lastIndexOf('.'), raw.lastIndexOf(','));
    if (last >= 0) {
      var sep = raw.charAt(last);
      var after = raw.length - last - 1;
      var count = raw.split(sep).length - 1;
      var other = sep === '.' ? ',' : '.';
      if (raw.indexOf(other) >= 0) {
        dec = sep; thou = other;                 // both kinds: last one is decimal
      } else if (count > 1 || after === 3) {
        thou = sep;                              // 1.955.239 or 1,955
      } else {
        dec = sep;                               // 5,3
      }
    }
    if (dec) {
      var at = raw.lastIndexOf(dec);
      decimals = raw.length - at - 1;
      intPart = raw.slice(0, at);
    }
    var digits = intPart.split(thou || '\u0000').join('') + (decimals ? '.' + raw.slice(raw.lastIndexOf(dec) + 1) : '');
    return { prefix: m[1], suffix: m[3], value: parseFloat(digits), decimals: decimals, dec: dec, thou: thou };
  }

  function formatNumber(p, v) {
    var s = v.toFixed(p.decimals);
    var parts = s.split('.');
    if (p.thou) { parts[0] = parts[0].replace(/\B(?=(\d{3})+(?!\d))/g, p.thou); }
    return p.prefix + parts[0] + (parts.length > 1 ? p.dec + parts[1] : '') + p.suffix;
  }

  function countUp(el) {
    var html = el.innerHTML;
    var p = parseNumber(el.textContent);
    if (!p || !isFinite(p.value)) { return; }
    var entry = { el: el, html: html, raf: 0 };
    var start = performance.now(), dur = 1200;
    function step(now) {
      var t = Math.min(1, (now - start) / dur);
      var e = 1 - Math.pow(1 - t, 3);
      if (t >= 1) {
        el.innerHTML = html;
        counting = counting.filter(function (c) { return c !== entry; });
        return;
      }
      el.textContent = formatNumber(p, p.value * e);
      entry.raf = requestAnimationFrame(step);
    }
    counting.push(entry);
    el.textContent = formatNumber(p, 0);
    entry.raf = requestAnimationFrame(step);
  }

  // ---------- viewer ----------

  var deck = document.getElementById('deck');
  var counter = document.getElementById('counter');
  var slides = Array.prototype.filter.call(deck.children, function (el) {
    return el.tagName === 'SECTION' && !el.hasAttribute('hidden');
  });
  var current = -1;

  function fit() {
    var s = Math.min(window.innerWidth / W, window.innerHeight / H);
    var tx = (window.innerWidth - W * s) / 2;
    var ty = (window.innerHeight - H * s) / 2;
    slides.forEach(function (el) {
      el.style.transform = 'translate(' + tx + 'px,' + ty + 'px) scale(' + s + ')';
    });
  }

  function show(i) {
    if (!slides.length) { return; }
    i = Math.max(0, Math.min(slides.length - 1, i));
    stopCounting();
    if (current >= 0 && slides[current]) { slides[current].classList.remove('active'); }
    current = i;
    var el = slides[i];
    el.classList.add('active');
    counter.textContent = (i + 1) + ' / ' + slides.length;
    if (location.hash !== '#' + (i + 1)) { history.replaceState(null, '', '#' + (i + 1)); }

    Array.prototype.forEach.call(el.querySelectorAll('x-connector'), function (c) { c.draw(); });
    Array.prototype.forEach.call(el.querySelectorAll('svg'), function (svg) {
      if (svg.setCurrentTime) { svg.setCurrentTime(0); }
      if (svg.unpauseAnimations) { svg.unpauseAnimations(); }
    });
    Array.prototype.forEach.call(el.querySelectorAll('.n'), countUp);
  }

  function fromHash() {
    var n = parseInt(location.hash.slice(1), 10);
    return isNaN(n) ? 0 : n - 1;
  }

  document.addEventListener('keydown', function (e) {
    if (e.ctrlKey || e.metaKey || e.altKey) { return; }
    var k = e.key, to = null;
    if (k === 'ArrowRight' || k === 'ArrowDown' || k === 'PageDown') { to = current + 1; }
    else if (k === 'ArrowLeft' || k === 'ArrowUp' || k === 'PageUp') { to = current - 1; }
    else if (k === 'Home') { to = 0; }
    else if (k === 'End') { to = slides.length - 1; }
    if (to === null) { return; }
    e.preventDefault();
    show(to);
  });
  window.addEventListener('resize', fit);
  window.addEventListener('hashchange', function () {
    var i = fromHash();
    if (i !== current) { show(i); }
  });

  fit();
  show(fromHash());
})();
