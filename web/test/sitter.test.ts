import { expect, spyOn, test } from "bun:test";
import { Frame } from "../src/game/frame";
import * as hammi from "../src/game/hammi";
import { coat } from "../src/game/sprites";
import type { PetView } from "../src/types";

(globalThis as any).window = { matchMedia: () => ({ matches: false }) };
const { Scene } = await import("../src/game/scene");

test("a hug right after the sitter leaves is with the housemate", () => {
  const looks = { form: "fluffy", secretForm: null, fur: "honey", patch: null } as const;
  const pet = { ...looks, id: 3, name: "Hammi", stage: "adult", mood: "happy", poops: 0, sitter: "Granny Hazel", visitor: null,
    housemate: { ...looks, form: "zoomy", id: 1, name: "Pip" } } as unknown as PetView;
  const [scene, frame] = [new Scene(), new Frame()];
  let now = 0;
  const clock = spyOn(performance, "now").mockImplementation(() => now);
  const drawn = spyOn(hammi, "drawHammi");
  const run = (ms: number) => {
    for (const end = now + ms; now < end; now += 80) scene.render(frame, now);
  };
  const granny = coat("granny", "cocoa");
  const seen = () => drawn.mock.calls.some(([, body]) => body === granny);
  scene.setPet(pet);
  run(8000);
  expect(seen()).toBe(true);
  scene.setPet({ ...pet, sitter: null });
  run(400);
  scene.react("hug");
  drawn.mockClear();
  run(3000);
  expect(seen()).toBe(false);
  expect(drawn.mock.calls.some(([, body]) => body === coat("zoomy", "honey"))).toBe(true);
  clock.mockRestore();
  drawn.mockRestore();
});
