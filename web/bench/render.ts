// Timings of drawing the two screens, see scripts/bench.sh.
import { Frame } from "../src/game/frame";
import type { PetView } from "../src/types";

(globalThis as any).window = { matchMedia: () => ({ matches: false }) };
const { Scene } = await import("../src/game/scene");
const { MeadowScene, MEADOW_H } = await import("../src/game/meadow");

const looks = { form: "fluffy", secretForm: null, fur: "honey", patch: null } as const;
const pet = {
  ...looks,
  id: 3,
  name: "Hammi",
  stage: "adult",
  habit: null,
  ageDays: 20,
  fullness: 20,
  fun: 60,
  energy: 70,
  poops: 2,
  asleep: false,
  lightsOff: false,
  wish: "snack",
  celebration: null,
  giftAvailable: true,
  eggOffered: true,
  visitor: null,
  housemate: { ...looks, id: 1, name: "Pip" },
  presentFrom: null,
} as unknown as PetView;

function time(name: string, times: number, run: (i: number) => void) {
  for (let i = 0; i < times / 10; i++) run(i);
  const began = performance.now();
  for (let i = 0; i < times; i++) run(i);
  console.log(`${name}: ${(((performance.now() - began) / times) * 1000).toFixed(2)} µs`);
}

const scene = new Scene();
scene.setPet(pet);
const frame = new Frame();
time("pet screen, one frame", 100_000, (i) => scene.render(frame, i * 80));

const meadow = new MeadowScene(Array.from({ length: 30 }, (_, i) => ({ ...looks, id: i + 1, name: "Pip", favouriteFood: null, hatchedAt: "", movedAt: "" })));
meadow.layout(100);
const world = new Frame(101, MEADOW_H);
time("Meadow with 30 pets, one frame", 20_000, (i) => meadow.render(world, i * 80, i % 300));
