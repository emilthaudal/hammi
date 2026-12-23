import type { Frame } from "./frame";

/**
 * `tints` are what pets wear, in the order of the shades from 3: white, brown, golden, pink, red, lavender. `furs` follow
 * from 9: three per colour, as in `COATS`, then the cheeks.
 */
export type Palette = { bg: string; ghost: string; mid: string; dark: string; tints: string[]; furs: string[] };

export const PALETTES: Record<"light" | "dark", Palette> = {
  light: { bg: "#c3cea0", ghost: "#b9c597", mid: "#7c8a63", dark: "#2b3424", tints: ["#fbf8ea", "#8b4f2a", "#e6bd3c", "#ec8fae", "#cf4b43", "#8f7fd0"], furs: [
    "#f6dc93", "#eac468", "#eac468", // honey
    "#fbf9ee", "#e2e8e4", "#e2e8e4", // snow
    "#c99b78", "#a97650", "#a97650", // cocoa
    "#f8c08a", "#ee9a50", "#ee9a50", // marmalade
    "#f4ead2", "#a08a7e", "#c9b6a6", // cookie
    "#8f9bd8", "#6c78bd", "#f6e6a0", // midnight
    "#f0a0a0",
  ] },
  dark: { bg: "#2c3327", ghost: "#30382b", mid: "#4f5a44", dark: "#97a57e", tints: ["#6a755c", "#6b4326", "#857026", "#874d62", "#833a34", "#5c5291"], furs: [
    // Night colours: dim, so the light outline and face stand out.
    "#806328", "#674f1d", "#674f1d", // honey
    "#687478", "#545f64", "#545f64", // snow
    "#62472f", "#4c3624", "#4c3624", // cocoa
    "#88491f", "#6d3715", "#6d3715", // marmalade
    "#6e6354", "#4a3b35", "#58493f", // cookie
    "#434c80", "#343b68", "#a39a5c", // midnight
    "#8a5059",
  ] },
};

/** Each screen's frame at one pixel per cell, scaled up when it is painted. WebKit draws late, so they can't share one. */
const cellsOf = new WeakMap<CanvasRenderingContext2D, HTMLCanvasElement>();

/** "#rrggbb" as the number that image data holds. */
function abgr(hex: string): number {
  const c = Number.parseInt(hex.slice(1), 16);
  return (0xff000000 | ((c & 255) << 16) | (c & 0xff00) | (c >> 16)) >>> 0;
}

/** Paints the frame at `scale` device pixels per LCD pixel, leaving a `gap` between cells. */
export function paint(ctx: CanvasRenderingContext2D, f: Frame, scale: number, gap: number, pal: Palette) {
  const cells = cellsOf.get(ctx) ?? document.createElement("canvas");
  cellsOf.set(ctx, cells);
  const cellsCtx = cells.getContext("2d")!;
  if (cells.width !== f.w || cells.height !== f.h) {
    cells.width = f.w;
    cells.height = f.h;
  }
  const colours = [pal.ghost, pal.mid, pal.dark, ...pal.tints, ...pal.furs].map(abgr);
  const image = cellsCtx.createImageData(f.w, f.h);
  const pixels = new Uint32Array(image.data.buffer);
  for (let i = 0; i < pixels.length; i++) pixels[i] = colours[f.px[i]];
  cellsCtx.putImageData(image, 0, 0);
  ctx.imageSmoothingEnabled = false;
  ctx.drawImage(cells, 0, 0, f.w * scale, f.h * scale);
  ctx.fillStyle = pal.bg;
  for (let x = 1; x <= f.w; x++) ctx.fillRect(x * scale - gap, 0, gap, f.h * scale);
  for (let y = 1; y <= f.h; y++) ctx.fillRect(0, y * scale - gap, f.w * scale, gap);
}
