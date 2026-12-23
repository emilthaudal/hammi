import { expect, spyOn, test } from "bun:test";
import { Frame } from "../src/game/frame";
import { SeedCatch } from "../src/game/games/catch";
import { WheelRun } from "../src/game/games/jump";
import { ADULTS, BODIES, type Body } from "../src/game/sprites";

// Every body has to be able to play, whatever it wears.
const bodies: [string, Body][] = Object.entries({ ...BODIES, ...ADULTS });
const random = spyOn(Math, "random").mockReturnValue(0);
const ctx = (body: Body) => ({ pet: {}, body, hat: null }) as never;

/** How long (ms) the time to jump over the next pebble is, once `cleared` are behind. */
function jumpWindow(body: Body, fps: number, cleared: number): number {
  const STEP = 10;
  let window = 0;
  const clears = (jumpAt: number) => {
    const game = new WheelRun() as any;
    game.cleared = game.spawned = cleared;
    for (let i = 0; ; i++) {
      const t = 1000 + (i * 1000) / fps;
      if (jumpAt <= t) {
        game.press(1, true);
        jumpAt = Infinity;
      }
      game.render(new Frame(), t, ctx(body));
      if (game.hitAt !== null) return false;
      if (game.cleared > cleared) return true;
    }
  };
  for (let jumpAt = 2400; jumpAt < 4800; jumpAt += STEP) if (clears(jumpAt)) window += STEP;
  return window;
}

test.each(bodies)("Wheel Run is fair for %s, and stays a game", (_, body) => {
  for (const fps of [30, 60, 90, 120])
    for (const cleared of [0, 19]) {
      const window = jumpWindow(body, fps, cleared);
      expect(window).toBeGreaterThanOrEqual(300);
      expect(window).toBeLessThanOrEqual(600);
    }
});

/** Plays a whole game, pressing up to `sloppy` ms too early or too late each time. Returns the pebbles cleared. */
function play(body: Body, fps: number, sloppy: number, roll: () => number): number {
  random.mockImplementation(roll);
  const game = new WheelRun() as any;
  const middle = 3 + body.face.cx + 0.5;
  let pressAt = Infinity;
  let aimedAt: unknown = null;
  for (let i = 0; game.endAt === null; i++) {
    const t = 1000 + (i * 1000) / fps;
    const next = game.pebbles.find((p: { cleared: boolean }) => !p.cleared);
    if (next && next !== aimedAt) {
      // Be at the top of the hop when the pebble's middle passes.
      aimedAt = next;
      pressAt = t + ((next.x + 2.5 - middle) / game.speed()) * 1000 - 485 + (roll() * 2 - 1) * sloppy;
    }
    if (t >= pressAt) {
      game.press(1, true);
      pressAt = Infinity;
    }
    game.render(new Frame(), t, ctx(body));
  }
  random.mockReset().mockReturnValue(0);
  return game.cleared;
}

test.each(bodies)("someone a little sloppy clears every pebble in Wheel Run with %s", (_, body) => {
  let seed = 7;
  const roll = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  for (const fps of [30, 60, 120]) for (let n = 0; n < 5; n++) expect(play(body, fps, 120, roll)).toBe(20);
});

test.each(bodies)("%s can reach the seeds at both edges in Seed Catch", (_, body) => {
  for (const [dir, roll] of [[-1, 0], [1, 0.999]] as const) {
    random.mockReturnValue(roll);
    const game = new SeedCatch() as any;
    game.press(dir, true);
    for (let t = 0; t < 6000; t += 16) game.render(new Frame(), 1000 + t, ctx(body));
    expect(game.caught).toBeGreaterThan(0);
  }
  random.mockReturnValue(0);
});
