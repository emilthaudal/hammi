import { expect, test } from "bun:test";
import { composeHammi, type Expr } from "../src/game/hammi";
import { furOf } from "../src/game/looks";
import { ADULTS, BODIES, coat } from "../src/game/sprites";

const EXPRESSIONS: Expr[] = ["normal", "blink", "drowsy", "happy", "sad", "eat", "eatOpen", "nope", "love", "sleep", "yawn"];
const CHEEK = 27;

// The face is drawn over the body, so a cheek in its way would be lost.
test("every face leaves both cheeks whole, mirrored around it", () => {
  for (const name of Object.keys({ ...BODIES, ...ADULTS }) as (keyof typeof BODIES | keyof typeof ADULTS)[]) {
    const body = coat(name, "snow");
    // Curious wears glasses, so this also shows that nothing worn hides a cheek.
    for (const frame of [0, 1])
      for (const expr of EXPRESSIONS)
        for (const look of [-1, 0, 1]) {
          const { w, data } = composeHammi(body, frame, expr, look);
          const cheeks = [...data].flatMap((v, at) => (v === CHEEK ? [[at % w, Math.floor(at / w)]] : []));
          const mirrored = cheeks.map(([x, y]) => [2 * body.face.cx - x, y]);
          expect([name, expr, look, cheeks.length]).toEqual([name, expr, look, 4]);
          expect(new Set(mirrored.map(String))).toEqual(new Set(cheeks.map(String)));
        }
  }
});

test("a pet without a colour counts as the original", () => {
  expect(furOf({ fur: null })).toBe("original");
});
