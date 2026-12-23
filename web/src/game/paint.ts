import type { Frame } from "./frame";

/** `tints` are in the order of the shades from 3: snow, cocoa, marmalade, cookie, midnight, honey, pink, red, lavender. */
export type Palette = { bg: string; ghost: string; mid: string; dark: string; tints: string[] };

export const PALETTES: Record<"light" | "dark", Palette> = {
  light: { bg: "#c3cea0", ghost: "#b9c597", mid: "#7c8a63", dark: "#2b3424", tints: ["#fbf8ea", "#8b4f2a", "#ee8522", "#5f8fae", "#4650b4", "#e6bd3c", "#ec8fae", "#cf4b43", "#8f7fd0"] },
  dark: { bg: "#2c3327", ghost: "#30382b", mid: "#4f5a44", dark: "#97a57e", tints: ["#6a755c", "#6b4326", "#96601d", "#3f6277", "#3f4994", "#857026", "#874d62", "#833a34", "#5c5291"] },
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
  const colours = [pal.ghost, pal.mid, pal.dark, ...pal.tints].map(abgr);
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
