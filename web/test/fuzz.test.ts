import { afterAll, expect, spyOn, test } from "bun:test";
import { Frame } from "../src/game/frame";
import { TREASURES } from "../src/game/treasures";
import type { Decoration, PetCard, PetView, Reaction } from "../src/types";

// Seeded random pets, taps and times through the two screens. FUZZ_CASES multiplies the number of cases and FUZZ_SEED
// picks other ones: FUZZ_CASES=500 FUZZ_SEED=2 bun test fuzz

(globalThis as any).window = { matchMedia: () => ({ matches: false }) };
const { Scene } = await import("../src/game/scene");
const { MeadowScene, MEADOW_H } = await import("../src/game/meadow");

let seed = Number(process.env.FUZZ_SEED ?? 1);
const roll = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
const random = spyOn(Math, "random").mockImplementation(roll);
let now = 1000;
const clock = spyOn(performance, "now").mockImplementation(() => now);
afterAll(() => {
  random.mockRestore();
  clock.mockRestore();
});

const cases = (n: number) => n * Number(process.env.FUZZ_CASES ?? 1);
const int = (from: number, to: number) => from + Math.floor(roll() * (to - from + 1));
const pick = <T>(from: readonly T[]) => from[int(0, from.length - 1)];
const maybe = <T>(value: () => T) => (roll() < 0.5 ? value() : null);

const FORMS = ["chonky", "zoomy", "fluffy", "snuggly"] as const;
const SECRET = ["blossom", "dreamy", "curious", "starry"] as const;
const FURS = ["honey", "snow", "cocoa", "marmalade", "cookie", "midnight"] as const;
const FOODS = ["seeds", "carrot", "corn", "sunflower", "strawberry", "peanut"] as const;
const REACTIONS = ["delighted", "favourite", "yum", "full", "happy", "clean", "nothing", "love", "lights_on", "lights_off", "asleep", "yawn", "egg"] as const;

const looks = () => ({
  name: pick(["Hammi", "", "Å 🐹", "x".repeat(16)]),
  form: maybe(() => pick(FORMS)),
  secretForm: maybe(() => pick(SECRET)),
  fur: maybe(() => pick(FURS)),
  patch: maybe(() => pick(FURS)),
  greyPatch: roll() < 0.2,
});
const card = (id: number): PetCard => ({ id, ...looks(), favouriteFood: null, hatchedAt: "2026-01-01T00:00:00Z", movedAt: "2026-02-01T00:00:00Z" });

const view = (id: number): PetView => ({
  id,
  ...looks(),
  stage: pick(["egg", "baby", "kid", "adult"]),
  habit: maybe(() => pick(FORMS)),
  hatchesAt: maybe(() => "2026-01-01T00:05:00Z"),
  ageDays: roll() * 400,
  fullness: int(0, 100),
  fun: int(0, 100),
  energy: int(0, 100),
  poops: int(0, 4),
  asleep: roll() < 0.2,
  groggy: roll() < 0.2,
  lightsOff: roll() < 0.2,
  mood: pick(["happy", "okay", "sad"]),
  serverTime: "2026-01-01T00:00:00Z",
  events: [],
  wish: maybe(() => pick(["meal", "snack", "play", "clean", "pet"])),
  celebration: maybe(() => ({ kind: pick(["birthday", "special"] as const), text: "hooray" })),
  giftAvailable: roll() < 0.3,
  favouriteFood: maybe(() => pick(FOODS)),
  eggOffered: roll() < 0.3,
  visitor: roll() < 0.3 ? { ...looks(), id: pick([0, 3]), stage: pick(["baby", "kid", "adult"]), from: maybe(() => "Home") ?? undefined } : null,
  housemate: roll() < 0.3 ? card(pick([1, 2])) : null,
  presentFrom: maybe(() => "Pip"),
  sitter: roll() < 0.2 ? "Granny Hazel" : null,
});

test("the pet screen draws whatever happens", () => {
  for (let n = 0; n < cases(60); n++) {
    const scene = new Scene();
    const frame = new Frame();
    let id = 2;
    for (let step = 0; step < 60; step++) {
      now += pick([1, 16, 80, 500, 2000, 8000]);
      const what = int(0, 11);
      if (what === 0) scene.setPet(view((id += roll() < 0.1 ? 1 : 0)));
      else if (what === 1) scene.applyAction(view(id), pick(REACTIONS) as Reaction, pick(["meal", "snack", "play", "clean", "pet", "lights"]));
      else if (what === 2) scene.applyGift(view(id), pick(TREASURES).id, roll() < 0.5, roll() < 0.5);
      else if (what === 3) scene.react(pick(["hug", "grow", "hatch"]));
      else if (what === 4) scene.openPicker(() => {});
      else if (what === 5) scene.openFoodPicker(pick(["meal", "snack"]), () => {});
      else if (what === 6) scene.input(pick(["A", "B", "B", "C"]), roll() < 0.7);
      else if (what === 7) scene.touch(roll(), roll(), roll() < 0.7);
      else if (what === 8) scene.setMode("stats");
      else if (what === 9) scene.nextStatsPage(roll() < 0.5);
      else if (what === 10) {
        scene.hitsPresent(roll(), roll());
        scene.hitsHousemate(roll(), roll());
        scene.hitsEgg(roll(), roll());
      }
      for (let i = int(0, 4); i > 0; i--) scene.render(frame, (now += pick([16, 80, 400])));
      expect(frame.px.every((v) => v < 28)).toBe(true);
    }
  }
});

test("the Meadow draws however big it is, and treasures stay in it", () => {
  for (let n = 0; n < cases(100); n++) {
    const pets = Array.from({ length: int(0, 40) }, (_, i) => ({ ...card(i + 1), movedAt: "2026-02-01T00:00:00Z" }));
    const scene = new MeadowScene(pets);
    const width = int(1, 300);
    scene.layout(width);
    const items: Decoration[] = TREASURES.filter(() => roll() < 0.3).map((t) => ({ item: t.id, x: int(0, 1000), y: int(0, 1000) }));
    scene.decorate(items);
    const frame = new Frame(width + 1, MEADOW_H);
    for (let step = 0; step < 10; step++) {
      scene.selected = maybe(() => int(0, 40));
      scene.away = maybe(() => int(0, 40));
      scene.held = items.length ? maybe(() => pick(items).item) : null;
      if (pets.length) scene.cuddle(pick(pets).id);
      scene.render(frame, (now += 500), int(0, Math.max(0, scene.width - width)));
      for (const spot of [scene.spotAt(int(-500, 800), int(-500, 500)), scene.freeSpot()])
        for (const v of spot) expect(v >= 0 && v <= 1000 && Number.isInteger(v)).toBe(true);
      scene.hit(int(-10, width), int(-10, 70));
    }
  }
});
