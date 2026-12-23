import type { Decoration, MeadowPet, TreasureId } from "../types";
import { critter, drawCritter, live, type Critter } from "./critter";
import { blit, type Bitmap, type Frame } from "./frame";
import { bodySize, hatFor, reducedMotion } from "./hammi";
import * as S from "./sprites";
import { TREASURE_BITMAPS } from "./treasures";

export const MEADOW_H = 60;
/** The three depths the pets live at, as the row under their feet. */
const ROWS = [35, 46, 57];
const HORIZON = 17;
/** Width per pet when it's crowded. Neighbours are at different depths. */
const SPACING = 15;
/** Treasures are nine cells wide and high, and stand between the hills and the front. */
const SIZE = 9;
const BACK = HORIZON + SIZE;

/** Something that stands in the grass, with its feet above row `y`. */
type Thing = { x: number; y: number; frames: Bitmap[]; item?: TreasureId };

/** A number in [0, 1) that is always the same for the same `n`, so the Meadow looks the same every visit. */
function scatter(n: number): number {
  const s = Math.sin(n * 127.1) * 43758.5453;
  return s - Math.floor(s);
}

/** Where every former pet lives. Coordinates are cells in a world that can be wider than the screen. */
export class MeadowScene {
  width = 0;
  selected: number | null = null;
  /** Night by the device's clock, when everyone sleeps. */
  night = false;
  /** Who is out visiting. */
  away: number | null = null;
  /** The treasure that is being moved, drawn in front of everyone. */
  held: TreasureId | null = null;
  private critters: (Critter & { row: number })[];
  private plants: Thing[] = [];
  private decorations: Decoration[] = [];
  /** The plants and the decorations, back to front. */
  private things: Thing[] = [];
  /** The part of the world on screen. */
  private cam = 0;
  private view = 0;
  private hat = hatFor({ celebration: null });
  private still = reducedMotion();

  constructor(pets: MeadowPet[]) {
    this.critters = pets.map((pet, i) => ({
      ...critter(pet.id, S.adultBody(pet), scatter(pet.id) < 0.5 ? -1 : 1),
      row: (i + 1) % ROWS.length,
    }));
  }

  /** Spread everyone out over a world that is at least `view` cells wide. */
  layout(view: number) {
    const n = this.critters.length;
    const width = Math.max(view, n * SPACING + 16);
    if (width === this.width) return;
    this.width = width;
    const spacing = width / Math.max(1, n);
    this.critters.forEach((c, i) => {
      const { w } = bodySize(c.body);
      const home = spacing * (i + 0.5) - w / 2;
      const roam = Math.min(30, Math.max(4, (spacing * ROWS.length - w) / 2));
      c.min = Math.max(2, Math.round(home - roam));
      c.max = Math.max(c.min, Math.min(width - w - 2, Math.round(home + roam)));
      if (c.x < c.min || c.x > c.max) c.x = Math.round(Math.min(c.max, Math.max(c.min, home)));
    });
    this.plants = Array.from({ length: Math.floor(width / 4) }, (_, i) => ({
      x: Math.floor(scatter(i + 1) * width),
      y: HORIZON + 6 + Math.floor(scatter(i + 500) * (MEADOW_H - HORIZON - 6)),
      frames: S.PLANTS[Math.floor(scatter(i + 900) ** 1.6 * S.PLANTS.length)],
    }));
    this.arrange();
  }

  decorate(decorations: Decoration[]) {
    // A newer server may know treasures that this version can't draw.
    this.decorations = decorations.filter((d) => TREASURE_BITMAPS[d.item]);
    this.arrange();
  }

  private arrange() {
    const treasures = this.decorations.map(({ item, x, y }) => ({
      item,
      x: Math.round((x / 1000) * (this.width - SIZE)),
      y: Math.round(BACK + (y / 1000) * (MEADOW_H - BACK)),
      frames: [TREASURE_BITMAPS[item]],
    }));
    this.things = [...this.plants, ...treasures].sort((a, b) => a.y - b.y);
  }

  /** Where a treasure has its middle at this cell, in thousandths. */
  spotAt(x: number, y: number): [number, number] {
    const share = (cells: number, of: number) => Math.round(1000 * Math.min(1, Math.max(0, cells / of)));
    return [share(x - SIZE / 2, this.width - SIZE), share(y + SIZE / 2 - BACK, MEADOW_H - BACK)];
  }

  /** The middle of a treasure at this spot. */
  middleOf(x: number, y: number): [number, number] {
    return [(x / 1000) * (this.width - SIZE) + SIZE / 2, BACK + (y / 1000) * (MEADOW_H - BACK) - SIZE / 2];
  }

  /** Somewhere in view for the next treasure, away from the others. */
  freeSpot(): [number, number] {
    const taken = this.decorations.map((d) => this.middleOf(d.x, d.y));
    const room = ([x, y]: [number, number]) => Math.min(...taken.map(([tx, ty]) => Math.hypot(tx - x, ty - y)));
    // More than there are treasures, and random, so that two people decorating at once don't get the same one.
    const spots = Array.from({ length: 60 }, (): [number, number] => [
      this.cam + SIZE + Math.random() * (this.view - 2 * SIZE),
      BACK + Math.random() * (MEADOW_H - BACK - SIZE),
    ]);
    return this.spotAt(...spots.reduce((best, spot) => (room(spot) > room(best) ? spot : best)));
  }

  /** The pet at this spot, the nearest one first. */
  hit(x: number, y: number): number | null {
    const near = this.critters.filter((c) => c.id !== this.away).sort((a, b) => b.row - a.row);
    const found = near.find((c) => {
      const { w, h } = bodySize(c.body);
      return x >= c.x - 1 && x <= c.x + w + 1 && y >= ROWS[c.row] - h - 1 && y <= ROWS[c.row] + 1;
    });
    return found?.id ?? null;
  }

  centreOf(id: number): number {
    const c = this.critters.find((c) => c.id === id)!;
    return c.x + bodySize(c.body).w / 2;
  }

  cuddle(id: number) {
    const c = this.critters.find((c) => c.id === id);
    if (c) c.cuddled = performance.now();
  }

  /** Draws the part of the world that starts at `cam`. */
  render(f: Frame, t: number, cam: number) {
    const hour = new Date().getHours();
    this.night = hour >= 21 || hour < 7;
    this.cam = cam;
    this.view = f.w;
    f.clear();
    this.drawSky(f, t, cam);

    const sway = this.still ? 0 : t / 900;
    let next = 0;
    ROWS.forEach((ground, row) => {
      const until = row === ROWS.length - 1 ? MEADOW_H : ground;
      for (; next < this.things.length && this.things[next].y <= until; next++) {
        const p = this.things[next];
        if (p.x < cam - SIZE || p.x > cam + f.w) continue;
        const sprite = p.frames[Math.floor(sway + p.x / 9) % p.frames.length];
        blit(f, sprite, p.x - cam, p.y - sprite.h);
      }
      for (const c of this.critters) {
        if (c.row !== row || c.id === this.away) continue;
        const chosen = c.id === this.selected;
        if (!this.still && !this.night && !chosen) live(c, t);
        const { w } = bodySize(c.body);
        if (c.x + w + 8 > cam && c.x - 8 < cam + f.w)
          drawCritter(f, c, t, c.x - cam, ground, { hat: this.hat, still: this.still, night: this.night, chosen });
      }
    });
    const held = this.held && this.things.find((p) => p.item === this.held);
    if (held) blit(f, held.frames[0], held.x - cam, held.y - SIZE);
    if (this.night) this.drawFireflies(f, t, cam);
    else this.drawButterflies(f, t, cam);
  }

  private drawSky(f: Frame, t: number, cam: number) {
    // The hills are far away, so they move less than the grass.
    const far = cam * 0.4;
    for (let x = 0; x < f.w; x++) {
      const wx = x + far;
      const top = Math.round(HORIZON - 4 + 3 * Math.sin(wx / 15) + 1.5 * Math.sin(wx / 6.3));
      f.set(x, top, 1);
      for (let y = top + 2; y < HORIZON + 2; y++) if ((x + Math.floor(far) + y * 2) % 5 === 0) f.set(x, y, 1);
    }
    if (this.night) {
      for (let i = 0; i < f.w / 6; i++) {
        const twinkle = !this.still && Math.floor(t / 700 + i * 1.7) % 6 === 0;
        f.set(Math.floor(scatter(i + 40) * f.w), Math.floor(scatter(i + 70) * 8), twinkle ? 1 : 2);
      }
      blit(f, S.moon, f.w - 13, 2);
      return;
    }
    blit(f, S.sun, f.w - 13, 1);
    const drift = this.still ? 0 : t / 900;
    for (let i = 0; i < 1 + f.w / 70; i++) {
      const span = f.w + S.bigCloud.w * 2;
      const x = Math.floor((8 + i * 47 + drift) % span) - S.bigCloud.w;
      blit(f, S.bigCloud, x, 1 + ((i * 3) % 4));
    }
  }

  private drawButterflies(f: Frame, t: number, cam: number) {
    for (let i = 0; i < 1 + this.width / 90; i++) {
      const s = this.still ? 0 : t / 1000;
      const x = 30 + i * 90 + 16 * Math.sin(s * 0.5 + i) + 6 * Math.sin(s * 1.7);
      const y = 24 + 7 * Math.sin(s * 0.8 + i * 2) + 2 * Math.sin(s * 3);
      blit(f, S.butterfly[this.still ? 0 : Math.floor(t / 160) % 2], Math.round(x) - cam, Math.round(y));
    }
  }

  private drawFireflies(f: Frame, t: number, cam: number) {
    for (let i = 0; i < this.width / 9; i++) {
      const s = this.still ? 0 : t / 1000;
      if (Math.sin(s * 1.3 + i * 2.4) < 0.1) continue;
      const x = scatter(i + 200) * this.width + 4 * Math.sin(s * 0.6 + i);
      const y = HORIZON + 4 + scatter(i + 300) * 34 + 3 * Math.sin(s * 0.9 + i * 3);
      f.set(Math.round(x) - cam, Math.round(y), 2);
    }
  }
}
