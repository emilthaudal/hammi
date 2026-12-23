import { blit, type Frame } from "./frame";
import { bodySize, drawHammi, floatHearts, HOP, type Expr } from "./hammi";
import * as S from "./sprites";

// Pets from the Meadow, pottering about there, and anyone on a visit.

const CUDDLE_MS = 2200;

type Doing = "walk" | "pause" | "sniff" | "hop" | "nap";

export type Critter = {
  id: number;
  body: S.Body;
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

export function critter(id: number, body: S.Body, dir: -1 | 1): Critter {
  return { id, body, x: -1, min: 0, max: 0, dir, doing: "pause", since: 0, until: 0, lastStep: 0, cuddled: -CUDDLE_MS };
}

/** What it does next, a step at a time. A visitor doesn't nap. */
export function live(c: Critter, t: number, naps = true) {
  if (t >= c.until) {
    const roll = Math.random() * (naps ? 1 : 0.95);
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

type Look = {
  hat: S.HatKind | null;
  /** Reduced motion. */
  still: boolean;
  night?: boolean;
  /** Its card is open. */
  chosen?: boolean;
};

/** Draws it with its feet on row `ground`. */
export function drawCritter(f: Frame, c: Critter, t: number, x: number, ground: number, look: Look) {
  const { hat, still, night = false, chosen = false } = look;
  const { w, h } = bodySize(c.body);
  const e = t - c.cuddled;
  const cuddled = e < CUDDLE_MS;
  const doing = chosen || cuddled || still ? "pause" : c.doing;
  const asleep = night || (doing === "nap" && !cuddled);

  let expr: Expr = (t + c.id * 977) % 4100 < 160 ? "blink" : "normal";
  let dy = 0;
  if (asleep) {
    expr = "sleep";
    dy = still ? 1 : 1 + (Math.floor(t / 1400 + c.id / 2) % 2);
  } else if (cuddled) {
    expr = "love";
    dy = still ? 0 : HOP[Math.floor(e / 60) % HOP.length];
  } else if (doing === "hop") {
    expr = "happy";
    dy = HOP[Math.floor((t - c.since) / 70) % HOP.length];
  } else if (doing === "sniff") {
    expr = Math.floor(t / 260) % 2 ? "eat" : "eatOpen";
  }
  const top = ground - h + dy;
  const walking = doing === "walk" && !asleep;
  const frame = asleep ? 0 : Math.floor(t / (walking ? c.body.step * 1.6 : 600)) % 2;
  const pose = { frame: still ? 0 : frame, expr, look: walking ? 1 : 0, flip: c.dir < 0, hat };
  drawHammi(f, c.body, x, top, pose);

  if (doing === "sniff" && !asleep) blit(f, S.PLANTS[2][0], c.dir > 0 ? x + w : x - 3, ground - 5);
  if (asleep) {
    // Tucked into the grass.
    for (let i = -1; i < w; i += 4) blit(f, S.PLANTS[0][(i + c.id) & 1], x + i, ground - 3);
    const a = still ? 0.4 : ((t + c.id * 700) % 2800) / 2800;
    if (!cuddled) blit(f, a < 0.5 ? S.zSmall : S.zBig, x + w - 2 + Math.floor(a * 4), top - 1 - Math.floor(a * 7));
  }
  if (cuddled) floatHearts(f, still ? 700 : e, x, top, w);
  else if (chosen) {
    // A little arrow over the pet whose card is open.
    const ax = x + (c.dir < 0 ? w - 1 - c.body.face.cx : c.body.face.cx);
    const ay = top - (hat || c.body.cap ? 10 : 5) + (still ? 0 : Math.floor(t / 500) % 2);
    f.rect(ax - 2, ay, 5, 1, 2);
    f.rect(ax - 1, ay + 1, 3, 1, 2);
    f.set(ax, ay + 2, 2);
  }
}
