import type { MeadowPet } from "../types";
import { blit, type Bitmap, type Frame } from "./frame";
import { bodySize, drawHammi, floatHearts, hatFor, HOP, reducedMotion, type Expr } from "./hammi";
import * as S from "./sprites";

export const MEADOW_H = 60;
/** The three depths the pets live at, as the row under their feet. */
const ROWS = [35, 46, 57];
const HORIZON = 17;
/** Width per pet when it's crowded. Neighbours are at different depths. */
const SPACING = 15;
const CUDDLE_MS = 2200;

type Doing = "walk" | "pause" | "sniff" | "hop" | "nap";

type Critter = {
  id: number;
  body: S.Body;
  row: number;
  /** Left edge, and how far left and right it wanders. */
  x: number;
  min: number;
  max: number;
  dir: -1 | 1;
  doing: Doing;
  since: number;
  until: number;
  lastStep: number;
  cuddled: number;
};

type Plant = { x: number; y: number; frames: Bitmap[] };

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
  private critters: Critter[];
  private plants: Plant[] = [];
  private hat = hatFor({ celebration: null });
  private still = reducedMotion();

  constructor(pets: MeadowPet[]) {
    this.critters = pets.map((pet, i) => ({
      id: pet.id,
      body: S.adultBody(pet),
      row: (i + 1) % ROWS.length,
      x: -1,
      min: 0,
      max: 0,
      dir: scatter(pet.id) < 0.5 ? -1 : 1,
      doing: "pause",
      since: 0,
      until: 0,
      lastStep: 0,
      cuddled: -CUDDLE_MS,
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
    })).sort((a, b) => a.y - b.y);
  }

  /** The pet at this spot, the nearest one first. */
  hit(x: number, y: number): number | null {
    const near = [...this.critters].sort((a, b) => b.row - a.row);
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
    f.clear();
    this.drawSky(f, t, cam);

    const sway = this.still ? 0 : t / 900;
    let next = 0;
    ROWS.forEach((ground, row) => {
      const until = row === ROWS.length - 1 ? MEADOW_H : ground;
      for (; next < this.plants.length && this.plants[next].y <= until; next++) {
        const p = this.plants[next];
        if (p.x < cam - 6 || p.x > cam + f.w) continue;
        const sprite = p.frames[Math.floor(sway + p.x / 9) % 2];
        blit(f, sprite, p.x - cam, p.y - sprite.h);
      }
      for (const c of this.critters) {
        if (c.row !== row) continue;
        if (!this.still && !this.night && c.id !== this.selected) this.live(c, t);
        const { w } = bodySize(c.body);
        if (c.x + w + 8 > cam && c.x - 8 < cam + f.w) this.drawCritter(f, c, t, c.x - cam);
      }
    });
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

  private live(c: Critter, t: number) {
    if (t >= c.until) {
      const roll = Math.random();
      c.doing = roll < 0.5 ? "walk" : roll < 0.7 ? "pause" : roll < 0.84 ? "sniff" : roll < 0.95 ? "hop" : "nap";
      const [least, extra] = { walk: [2500, 4000], pause: [1000, 2500], sniff: [1600, 1600], hop: [1120, 0], nap: [6000, 6000] }[c.doing];
      c.since = t;
      c.until = t + least + Math.random() * extra;
      if (c.doing === "walk" && Math.random() < 0.4) c.dir = c.dir === 1 ? -1 : 1;
    }
    if (c.doing !== "walk" || t - c.lastStep < c.body.step * 0.8) return;
    c.lastStep = t;
    if (c.x + c.dir < c.min || c.x + c.dir > c.max) c.dir = c.dir === 1 ? -1 : 1;
    else c.x += c.dir;
  }

  private drawCritter(f: Frame, c: Critter, t: number, x: number) {
    const { w, h } = bodySize(c.body);
    const ground = ROWS[c.row];
    const e = t - c.cuddled;
    const cuddled = e < CUDDLE_MS;
    const chosen = c.id === this.selected;
    const doing = chosen || cuddled || this.still ? "pause" : c.doing;
    const asleep = this.night || (doing === "nap" && !cuddled);

    let expr: Expr = (t + c.id * 977) % 4100 < 160 ? "blink" : "normal";
    let dy = 0;
    if (asleep) {
      expr = "sleep";
      dy = this.still ? 1 : 1 + (Math.floor(t / 1400 + c.id / 2) % 2);
    } else if (cuddled) {
      expr = "love";
      dy = this.still ? 0 : HOP[Math.floor(e / 60) % HOP.length];
    } else if (doing === "hop") {
      expr = "happy";
      dy = HOP[Math.floor((t - c.since) / 70) % HOP.length];
    } else if (doing === "sniff") {
      expr = Math.floor(t / 260) % 2 ? "eat" : "eatOpen";
    }
    const top = ground - h + dy;
    const walking = doing === "walk" && !asleep;
    const frame = asleep ? 0 : Math.floor(t / (walking ? c.body.step * 1.6 : 600)) % 2;
    const pose = { frame: this.still ? 0 : frame, expr, look: walking ? 1 : 0, flip: c.dir < 0, hat: this.hat };
    drawHammi(f, c.body, x, top, pose);

    if (doing === "sniff" && !asleep) blit(f, S.PLANTS[2][0], c.dir > 0 ? x + w : x - 3, ground - 5);
    if (asleep) {
      // Tucked into the grass.
      for (let i = -1; i < w; i += 4) blit(f, S.PLANTS[0][(i + c.id) & 1], x + i, ground - 3);
      const a = this.still ? 0.4 : ((t + c.id * 700) % 2800) / 2800;
      if (!cuddled) blit(f, a < 0.5 ? S.zSmall : S.zBig, x + w - 2 + Math.floor(a * 4), top - 1 - Math.floor(a * 7));
    }
    if (cuddled) floatHearts(f, this.still ? 700 : e, x, top, w);
    else if (chosen) {
      // A little arrow over the pet whose card is open.
      const ax = x + (c.dir < 0 ? w - 1 - c.body.face.cx : c.body.face.cx);
      const ay = top - (this.hat || c.body.cap ? 10 : 5) + (this.still ? 0 : Math.floor(t / 500) % 2);
      f.rect(ax - 2, ay, 5, 1, 2);
      f.rect(ax - 1, ay + 1, 3, 1, 2);
      f.set(ax, ay + 2, 2);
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
