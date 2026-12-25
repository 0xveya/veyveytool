// Colors for our own designs: a few are chosen, the others follow from them and
// can be read on what's behind them.
"use strict";

veyveytool.colors = (() => {
  const WHITE = [255, 255, 255];
  const BLACK = [0, 0, 0];

  const isHex = (color) => /^#[0-9a-f]{6}$/i.test(color ?? "");
  const parse = (hex) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));
  const mix = (from, to, by) => from.map((part, i) => Math.round(part + (to[i] - part) * by));
  const css = (color, alpha = 100) => `rgb(${color.join(" ")} / ${alpha}%)`;

  const light = (color) => {
    const [r, g, b] = color.map((part) => {
      part /= 255;
      return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const contrast = (a, b) => {
    const [high, low] = [light(a), light(b)].sort((a, b) => b - a);
    return (high + 0.05) / (low + 0.05);
  };
  /** The one of black and white that's easier to read on `back`. */
  const ink = (back) => (contrast(WHITE, back) >= contrast(BLACK, back) ? WHITE : BLACK);

  /** `color`, moved towards `to` only as far as it takes to be read on all of `backs`. */
  function readable(color, backs, to, least = 4.5) {
    for (let by = 0; by < 1; by += 0.05) {
      const moved = mix(color, to, by);
      if (backs.every((back) => contrast(moved, back) >= least)) return moved;
    }
    return to;
  }

  return { WHITE, BLACK, isHex, parse, mix, css, ink, readable };
})();
