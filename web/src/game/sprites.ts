import type { Form, Fur, PetView, SecretForm } from "../types";
import { bitmap, clone, stamp, type Bitmap } from "./frame";

// `.` transparent, `o` unlit fill, `+` mid shade, `#` dark.
// Bodies are drawn without eyes or mouth; faces are added at runtime so every
// form can show every expression. Widths are odd so faces have a centre column.
// Bodies face right, which only matters for zoomy's headband tail.

export type Face = {
  /** Centre column of the face. */
  cx: number;
  eyeY: number;
  /** Left column of the left eye; the right eye mirrors it around `cx`. */
  eyeL: number;
  eyeW: 1 | 2;
  eyeH: 2 | 3;
  mouthY: number;
  /** Content closed eyes as the resting face. */
  sleepy?: boolean;
  lashes?: boolean;
  /** Row of the cheeks in a fur colour, when not right under the eyes. */
  cheekY?: number;
};

export type Body = {
  frames: Bitmap[];
  /** What it wears or holds, by frame, so that a fur colour only colours the fur. */
  worn?: [Bitmap, number, number][][];
  /** Worn when it has no other hat on. */
  cap?: Hat;
  face: Face;
  /** The shade of its coat in a fur colour, set by `coat`. */
  fur?: number;
  /** Milliseconds per wander step. */
  step: number;
};

const baby: Body = {
  frames: [
    bitmap([
      ".##.......##.",
      "#++#.###.#++#",
      "#+##+++++##+#",
      ".#+++++++++#.",
      "#+ooooooooo+#",
      "#ooooooooooo#",
      "#ooooooooooo#",
      "#++ooooooo++#",
      ".#ooooooooo#.",
      "..#########..",
      "..##.....##..",
    ]),
    bitmap([
      ".##.......##.",
      "#++#.###.#++#",
      "#+##+++++##+#",
      ".#+++++++++#.",
      "#+ooooooooo+#",
      "#ooooooooooo#",
      "#ooooooooooo#",
      "#++ooooooo++#",
      ".#ooooooooo#.",
      "..#########..",
      "...##...##...",
    ]),
  ],
  face: { cx: 6, eyeY: 5, eyeL: 3, eyeW: 1, eyeH: 2, mouthY: 7 },
  step: 380,
};

const kidRows = (feet: string) => [
  ".##.........##.",
  "#++#.#####.#++#",
  "#+##+++++++##+#",
  ".#+++++++++++#.",
  "#++ooooooooo++#",
  "#ooooooooooooo#",
  "#ooooooooooooo#",
  "#ooooooooooooo#",
  "#++ooooooooo++#",
  ".#ooooooooooo#.",
  "#ooo##ooo##ooo#",
  ".#ooooooooooo#.",
  "..###########..",
  feet,
];

const kid: Body = {
  frames: [bitmap(kidRows("..##.......##..")), bitmap(kidRows("...##.....##..."))],
  face: { cx: 7, eyeY: 5, eyeL: 3, eyeW: 2, eyeH: 2, mouthY: 7 },
  step: 320,
};

const chonkyRows = (feet: string) => [
  "...##.........##...",
  "..#++#.#####.#++#..",
  "..#+##+++++++##+#..",
  "..#+++++++++++++#..",
  ".#+++ooooooooo+++#.",
  ".#+ooooooooooooo+#.",
  "#+ooooooooooooooo+#",
  "#ooooooooooooooooo#",
  "#++ooooooooooooo++#",
  "#+++ooooooooooo+++#",
  "#++ooooooooooooo++#",
  "#ooooooooooooooooo#",
  "#ooooooo+++ooooooo#",
  ".#ooooo+ooo+ooooo#.",
  "..#ooooo+++ooooo#..",
  "...#############...",
  feet,
];

const chonky: Body = {
  frames: [bitmap(chonkyRows("...##.........##...")), bitmap(chonkyRows("....##.......##...."))],
  face: { cx: 9, eyeY: 6, eyeL: 5, eyeW: 2, eyeH: 3, mouthY: 9 },
  step: 520,
};

// The headband's tail trails on the left, behind a right-facing hamster.
const zoomyRows = (tail: [string, string], legs: [string, string]) =>
  [
    ".##.........##.",
    "#++#.#####.#++#",
    "#+##+++++++##+#",
    "###############",
    "#+ooooooooooo+#",
    "#ooooooooooooo#",
    "#ooooooooooooo#",
    "#++ooooooooo++#",
    ".#ooooooooooo#.",
    "#o#ooooooooo#o#",
    ".##ooooooooo##.",
    "..#ooooooooo#..",
    "..#ooooooooo#..",
    "..###########..",
    legs[0],
    legs[1],
  ].map((row, y) => (y === 3 ? tail[0] : y === 4 ? tail[1] : "...") + row);

const zoomy: Body = {
  frames: [
    bitmap(zoomyRows([".##", "#.."], ["..#o#.....#o#..", ".##.......##..."])),
    bitmap(zoomyRows(["###", "..."], ["...#o#...#o#...", "...##.....##..."])),
  ],
  face: { cx: 10, eyeY: 5, eyeL: 7, eyeW: 2, eyeH: 3, mouthY: 8 },
  step: 170,
};

// Solid outline with tufts of fur poking out at the sides and a fringe at the bottom.
const fluffyRows = (fringe: string) => [
  "...##.........##...",
  "..#++#.#####.#++#..",
  "..#+##+++++++##+#..",
  ".#+++++++++++++++#.",
  "##+++ooooooooo+++##",
  ".#+ooooooooooooo+#.",
  ".#ooooooooooooooo#.",
  "##ooooooooooooooo##",
  ".#+ooooooooooooo+#.",
  ".#++ooooooooooo++#.",
  "##+ooooooooooooo+##",
  ".#ooooooooooooooo#.",
  ".#ooooooooooooooo#.",
  "##ooooooooooooooo##",
  "..###############..",
  fringe,
];

const bow = bitmap(["##.#.##", "#+###+#", "##.#.##"]);

const fluffy: Body = {
  frames: [bitmap(fluffyRows("..#.#.#.#.#.#.#.#..")), bitmap(fluffyRows("...#.#.#...#.#.#..."))],
  worn: [[[bow, 6, 0]], [[bow, 6, 0]]],
  face: { cx: 9, eyeY: 6, eyeL: 5, eyeW: 2, eyeH: 3, mouthY: 9 },
  step: 400,
};

const snugglyRows = [
  "..##.........##..",
  ".#++#.#####.#++#.",
  ".#+##+++++++##+#.",
  ".#+++++++++++++#.",
  "#++++ooooooo++++#",
  "#+ooooooooooooo+#",
  "#ooooooooooooooo#",
  "#++ooooooooooo++#",
  "#ooooooooooooooo#",
  ".#ooooooooooooo#.",
  "#ooooooooooooooo#",
  "#ooooooooooooooo#",
  ".#ooooooooooooo#.",
  "..#ooooooooooo#..",
  "...###########...",
  "...##.......##...",
];

const bigHeart = bitmap([".##.##.", "#o+#++#", "#+++++#", ".#+++#.", "..#+#..", "...#..."]);
const smallHeart = bitmap([".......", "..#.#..", ".#o#+#.", ".#+++#.", "..#+#..", "...#..."]);
const paws = bitmap(["#o#.....#o#", ".#.......#."]);

const snuggly: Body = {
  frames: [bitmap(snugglyRows), bitmap(snugglyRows)],
  worn: [
    [[bigHeart, 5, 9], [paws, 3, 10]],
    [[smallHeart, 5, 9], [paws, 3, 10]],
  ],
  face: { cx: 8, eyeY: 5, eyeL: 4, eyeW: 2, eyeH: 2, mouthY: 7, sleepy: true },
  step: 600,
};

// --- The secret forms.

/** Peeks out of a big flower. */
const blossomRows = (feet: string) => [
  ".....................",
  ".....................",
  ".....##.......##.....",
  "....#++#######++#....",
  "....#+##+++++##+#....",
  "....#++ooooooo++#....",
  "...#+ooooooooooo+#...",
  "...#ooooooooooooo#...",
  "...#ooooooooooooo#...",
  "...#++ooooooooo++#...",
  "....#ooooooooooo#....",
  ".....##ooooooo##.....",
  ".....#o#######o#.....",
  "....#ooooooooooo#....",
  "....#ooooooooooo#....",
  ".....###########.....",
  feet,
];
const petals = bitmap([
  "........#####........",
  "..###..#ppppp#..###..",
  ".#ppp..#pwwwp#..ppp#.",
  ".#pw.............wp#.",
  ".###.............###.",
  "#ppw.............wpp#",
  "#pw...............wp#",
  "#pp...............pp#",
  ".##...............##.",
  "#pp...............pp#",
  "#ppw.............wpp#",
  ".#ppp...........ppp#.",
  "..###...........###..",
  "..#ww...........ww#..",
  "...##...........##...",
]);

const blossom: Body = {
  frames: [bitmap(blossomRows(".....##.......##.....")), bitmap(blossomRows("......##.....##......"))],
  worn: [[[petals, 0, 0]], [[petals, 0, 0]]],
  face: { cx: 10, eyeY: 6, eyeL: 6, eyeW: 2, eyeH: 2, mouthY: 8 },
  step: 420,
};

const dreamyRows = [
  "..##.........##..",
  ".#++#.#####.#++#.",
  ".#+##+++++++##+#.",
  ".#+++++++++++++#.",
  "#+++ooooooooo+++#",
  "#+ooooooooooooo+#",
  "#ooooooooooooooo#",
  "#++ooooooooooo++#",
  ".#ooooooooooooo#.",
  "#ooooooooooooooo#",
  "#ooooooooooooooo#",
  "#ooooooooooooooo#",
  "#ooooooooooooooo#",
  ".#ooooooooooooo#.",
  "..#############..",
  "...##.......##...",
];
const nightcap: Hat = {
  bmp: bitmap([
    "....####....",
    "..##llww##..",
    ".#wwllwwll#.",
    ".#wwll###l#.",
    "#lwwll#..##.",
    "#lwwll#.#ww#",
    "#########ww#",
    "#wwwwwww###.",
    "#########...",
  ]),
  x: 4,
};
/** A cuddly moon. */
const moonToy = bitmap(["..###...", ".#yy#...", "#yy#....", "#yy#..#.", "#yyy##y#", ".#yyyy#.", "..####.."]);

const dreamy: Body = {
  frames: [bitmap(dreamyRows), bitmap(dreamyRows)],
  worn: [[[moonToy, 4, 9]], [[moonToy, 4, 9]]],
  cap: nightcap,
  face: { cx: 8, eyeY: 5, eyeL: 4, eyeW: 2, eyeH: 2, mouthY: 6, sleepy: true },
  step: 640,
};

const curiousRows = (feet: string) => [
  "..##...........##..",
  ".#++#.#######.#++#.",
  ".#+##+++++++++##+#.",
  ".#+++++++++++++++#.",
  "#++ooooooooooooo++#",
  "#ooooooooooooooooo#",
  "#ooooooooooooooooo#",
  "#ooooooooooooooooo#",
  "#ooooooooooooooooo#",
  "#ooooooooooooooooo#",
  "#++ooooooooooooo++#",
  "#ooooooooooooooooo#",
  ".#ooooooooooooooo#.",
  ".#ooooooooooooooo#.",
  ".#ooooooooooooooo#.",
  "..#ooooooooooooo#..",
  "...#############...",
  feet,
];
const glasses = bitmap([".###.....###.", "#www#...#www#", "#www#####www#", "#www#...#www#", "#www#...#www#", ".###.....###."]);
const scarf = bitmap(["#rrrrrrrrrrr#", ".####rrr####.", "....#rrr#....", ".....###....."]);
const explorerHat: Hat = {
  bmp: bitmap([
    "..##...##..",
    ".#cc###cc#.",
    ".#ccccccc#.",
    ".#wwwwwww#.",
    "###########",
    "#ccccccccc#",
    ".#########.",
  ]),
  x: 5,
};

const curious: Body = {
  frames: [bitmap(curiousRows("...##.........##...")), bitmap(curiousRows("....##.......##...."))],
  worn: [[[glasses, 3, 4], [scarf, 3, 12]], [[glasses, 3, 4], [scarf, 3, 12]]],
  cap: explorerHat,
  // The cheeks go below the glasses.
  face: { cx: 9, eyeY: 6, eyeL: 5, eyeW: 1, eyeH: 2, mouthY: 10, cheekY: 10 },
  step: 260,
};

const starryRows = (feet: string) =>
  [
    ".##.........##.",
    "#++#.#####.#++#",
    "#+##+++++++##+#",
    ".#+++++++++++#.",
    "#++ooooooooo++#",
    "#ooooooooooooo#",
    "#ooooooooooooo#",
    "#++ooooooooo++#",
    ".#ooooooooooo#.",
    ".#ooooooooooo#.",
    "#ooooooooooooo#",
    "#ooooooooooooo#",
    "#ooooooooooooo#",
    ".#ooooooooooo#.",
    "..###########..",
    feet,
  ].map((row) => "....." + row);
/** Flies out behind it, on the left. */
const cape = [
  bitmap(["....##", "..##r#", "##rrr#", "#rrrr#", ".#rrr#", "..####"]),
  bitmap(["....##", "...#r#", "..#rr#", ".#rrr#", "#rrrr#", "######"]),
];
const star = [
  bitmap(["....#....", "####y####", "#yyyyyyy#", ".##yyy##.", ".#yy#yy#.", ".##...##."]),
  bitmap(["....#....", "####w####", "#yywwwyy#", ".##ywy##.", ".#yy#yy#.", ".##...##."]),
];

const starry: Body = {
  frames: [bitmap(starryRows("..##.......##..")), bitmap(starryRows("...##.....##..."))],
  worn: [
    [[cape[0], 0, 8], [star[0], 8, 9]],
    [[cape[1], 0, 8], [star[1], 8, 9]],
  ],
  face: { cx: 12, eyeY: 4, eyeL: 8, eyeW: 2, eyeH: 3, mouthY: 6 },
  step: 300,
};

const grannyRows = (feet: string) => [
  ".##.........##.",
  "#++#.#####.#++#",
  "#+##+++++++##+#",
  ".#+++++++++++#.",
  "#ooooooooooooo#",
  "#ooooooooooooo#",
  "#ooooooooooooo#",
  "#ooooooooooooo#",
  "#ooooooooooooo#",
  "#ooooooooooooo#",
  "#ooooooooooooo#",
  ".#ooooooooooo#.",
  "#ooooooooooooo#",
  "#ooooooooooooo#",
  ".#ooooooooooo#.",
  "..###########..",
  feet,
];
const roundGlasses = bitmap([".###...###.", "#www#.#www#", "#www###www#", "#www#.#www#", ".###...###."]);
const shawl = bitmap(["#lllllllllll#", ".##lllplll##.", "...##lpl##...", ".....###....."]);
const mobCap: Hat = {
  bmp: bitmap(["...#####...", ".##wwwww##.", "#wwwwwwwww#", "#ppppppppp#", ".#########."]),
  x: 5,
};

/** The sitter, who looks after the pet while everyone is away. */
const granny: Body = {
  frames: [bitmap(grannyRows("..##.......##..")), bitmap(grannyRows("...##.....##..."))],
  worn: [[[roundGlasses, 2, 4], [shawl, 1, 11]], [[roundGlasses, 2, 4], [shawl, 1, 11]]],
  cap: mobCap,
  face: { cx: 7, eyeY: 6, eyeL: 4, eyeW: 1, eyeH: 2, mouthY: 9, cheekY: 9 },
  step: 520,
};

export const BODIES = { baby, kid, granny } as const;
export const ADULTS: Record<Form | SecretForm, Body> = { chonky, zoomy, fluffy, snuggly, blossom, dreamy, curious, starry };

// --- Fur colours. Each colours the whole body and has pink cheeks; see `furs` in `PALETTES`.

/** Where each colour's shades start in a frame: its coat, then its ears and brow, then its other markings. */
export const COATS: Record<Fur, number> = { honey: 9, snow: 12, cocoa: 15, marmalade: 18, cookie: 21, midnight: 24 };
const CHEEK = 27;
const [COAT, SHADE, MARK] = [0, 1, 2];

/** Where a fur pixel is, for the markings. */
type Spot = { v: number; x: number; y: number; ear: boolean; face: Face; h: number };

const byShade = ({ v }: Spot) => (v === 1 ? SHADE : COAT);

/** Which of its colour's shades each fur pixel gets, from its shade in a pet from before the colours. */
const MARKINGS: Record<Fur, (s: Spot) => number> = {
  honey: byShade,
  snow: byShade,
  cocoa: byShade,
  marmalade: (s) => {
    const side = Math.abs(s.x - s.face.cx) > s.face.cx - s.face.eyeL + 1;
    return s.v === 1 || (side && s.y % 2 === 0) ? SHADE : COAT;
  },
  cookie: (s) => {
    if (s.ear) return SHADE;
    const dx = Math.abs(s.x - s.face.cx) - (s.face.cx - s.face.eyeL - (s.face.eyeW - 1) / 2);
    const dy = s.y - s.face.eyeY - (s.face.eyeH - 1) / 2;
    const rings = (dx / (s.face.eyeW / 2 + 1)) ** 2 + (dy / (s.face.eyeH / 2 + 1)) ** 2 < 1;
    return rings || s.y > s.face.mouthY + (s.h > 13 ? 3 : 1) ? MARK : COAT;
  },
  midnight: (s) => {
    const muzzle = ((s.x - s.face.cx) / (s.face.cx - s.face.eyeL + 1.6)) ** 2 + ((s.y - s.face.mouthY + 0.8) / 3.1) ** 2 < 1;
    return s.v === 0 && !muzzle && (s.x * 5 + s.y * 7) % 23 === 0 ? MARK : byShade(s);
  },
};

/** The patch over one ear: another fur, or the grey of a pet from before the colours. */
type Patch = Fur | "original" | null;

export const patchOf = (p: Pick<PetView, "patch" | "greyPatch">): Patch => (p.greyPatch ? "original" : p.patch);

const coats = new Map<string, Body>();

/**
 * The body in a fur colour, wearing its things, with a `patch` over one ear if it has that from someone in the Meadow.
 * No colour, or one only a newer server knows, is the look from before the colours.
 */
export function coat(name: keyof typeof BODIES | keyof typeof ADULTS, fur: Fur | null, patch: Patch = null): Body {
  const key = `${name} ${fur} ${patch}`;
  const known = coats.get(key);
  if (known) return known;
  const plain = name in BODIES ? BODIES[name as keyof typeof BODIES] : ADULTS[name as keyof typeof ADULTS];
  const mark = fur ? MARKINGS[fur] : undefined;
  const base = mark && COATS[fur!];
  const { cx, eyeL, eyeW, eyeY, eyeH, cheekY = eyeY + eyeH } = plain.face;
  const frames = plain.frames.map((frame, i) => {
    const b = clone(frame);
    b.data.forEach((v, at) => {
      if (v !== 0 && v !== 1) return;
      const [x, y] = [at % b.w, Math.floor(at / b.w)];
      const ear = v === 1 && y < 3 && Math.abs(x - cx) > cx - eyeL;
      if (patch && x < eyeL + eyeW && y < eyeY) b.data[at] = patch in COATS ? COATS[patch as Fur] + SHADE : 1;
      else if (mark) b.data[at] = base! + mark({ v, x, y, ear, face: plain.face, h: b.h });
    });
    if (mark) for (const x of [eyeL - 2, eyeL - 1]) for (const at of [x, 2 * cx - x]) b.data[cheekY * b.w + at] = CHEEK;
    plain.worn?.[i].forEach(([thing, x, y]) => stamp(b, thing, x, y));
    return b;
  });
  const body = { ...plain, frames, fur: base };
  coats.set(key, body);
  return body;
}

/** An adult's body. `secretForm` can be one that only a newer app knows. */
export function adultBody(p: Pick<PetView, "form" | "secretForm" | "fur" | "patch" | "greyPatch">): Body {
  const name = p.secretForm && p.secretForm in ADULTS ? p.secretForm : (p.form ?? "snuggly");
  return coat(name, p.fur, patchOf(p));
}

export const egg = bitmap([
  "...####...",
  "..#oooo#..",
  ".#oo++oo#.",
  ".#o++++o#.",
  "#oo++++oo#",
  "#ooo++ooo#",
  "#oooooooo#",
  "#+oo++oo+#",
  "#++o++o++#",
  ".#oooooo#.",
  "..######..",
]);

export const eggCrack = bitmap([
  "..........",
  "..........",
  "..........",
  "..........",
  "..........",
  "...#......",
  "..#.#..#..",
  ".....##.#.",
  "..........",
  "..........",
  "..........",
]);

export const poop = bitmap([
  "..#..",
  ".#+#.",
  ".###.",
  "#+#+#",
  "#####",
]);

export const stink = [bitmap(["#.", ".#", "#."]), bitmap([".#", "#.", ".#"])];

export const zSmall = bitmap(["###", ".#.", "###"]);
export const zBig = bitmap(["####", "..#.", ".#..", "####"]);

export const HEART_ROWS = [".#.#.", "#####", ".###.", "..#.."];
export const heart = bitmap(HEART_ROWS);

/** An arm around someone, reaching to the right. The `o`s take the colour of its fur. */
export const arm = bitmap(["#####.", "ooooo#", "ooooo#", "#####."]);

export const heartFull = bitmap([
  ".##.##.",
  "#######",
  "#######",
  ".#####.",
  "..###..",
  "...#...",
]);

export const heartEmpty = bitmap([
  ".##.##.",
  "#oo#oo#",
  "#ooooo#",
  ".#ooo#.",
  "..#o#..",
  "...#...",
]);

export const sparkleBig = bitmap(["..#..", "..#..", "##.##", "..#..", "..#.."]);
export const sparkleSmall = bitmap(["#.#", ".#.", "#.#"]);

export const cloud = bitmap([
  ".###.##.",
  "#ooo#oo#",
  "#oooooo#",
  ".######.",
]);
export const rain = [bitmap(["#...#...", "..#...#."]), bitmap(["..#...#.", "#...#..."])];

export const bulb = bitmap([".###.", "#ooo#", "#ooo#", ".#o#.", ".###.", "..#.."]);

export const meal = [
  bitmap([".+o+o+.", "+o+o+o+", "#######", "#+++++#", ".#####."]),
  bitmap([".......", "..+o+..", "#######", "#+++++#", ".#####."]),
  bitmap([".......", ".......", "#.....#", "#+++++#", ".#####."]),
];

export const seed = [
  bitmap([".#.", "#+#", "#o#", "#+#", "#o#", ".#."]),
  bitmap(["...", "...", "#o#", "#+#", "#o#", ".#."]),
  bitmap(["...", "...", "...", "...", "#o#", ".#."]),
];

export const heartOutline = bitmap([".#.#.", "#o#o#", ".#o#.", "..#.."]);

// --- Hats. Each sits with its bottom row on the hamster's head; `x` is the column over the face centre.

export type HatKind = "party" | "pumpkin" | "santa" | "heart";
export type Hat = { bmp: Bitmap; x: number; lift?: number };
export const HATS: Record<HatKind, Hat> = {
  party: {
    bmp: bitmap([".#.#.", "..#..", "..#..", ".###.", ".#o#.", "#####", "#o#o#", "#####"]),
    x: 2,
  },
  pumpkin: {
    bmp: bitmap(["....#..", "...##..", ".#####.", "#+#+#+#", "#+#+#+#", "#+#+#+#", ".#####."]),
    x: 3,
    lift: 2,
  },
  santa: {
    bmp: bitmap([
      "........##.",
      "......##oo#",
      "....##++##.",
      "...#+++#...",
      "..#+++++#..",
      ".#ooooooo#.",
      ".#########.",
    ]),
    x: 5,
  },
  heart: { bmp: bitmap([".##.##.", "#o#####", "#######", ".#####.", "..###..", "...#...", "...#..."]), x: 3 },
};

// --- Surprises.

const cakeRows = (flame: string) => [
  flame,
  "...#+#...",
  "....#....",
  "....#....",
  ".#######.",
  "#o#o#o#o#",
  "#+++++++#",
  "#+o+o+o+#",
  "#########",
];
export const cake = [bitmap(cakeRows("....#....")), bitmap(cakeRows("...#....."))];

export const presentLid = bitmap([".##...##.", "#oo#.#oo#", ".##o#o##.", "#########", "#ooo#ooo#", "#########"]);
/** The lid of what a visitor from the Meadow leaves, with a flower for a bow. */
export const flowerLid = bitmap(["..##.##..", ".#oo#oo#.", ".#o#+#o#.", "#########", "#ooo#ooo#", "#########"]);
export const presentBox = bitmap(["#+++#+++#", "#+++#+++#", "#+++#+++#", "#########"]);

export const bubble = bitmap([
  ".###########.",
  "#ooooooooooo#",
  "#ooooooooooo#",
  "#ooooooooooo#",
  "#ooooooooooo#",
  "#ooooooooooo#",
  "#ooooooooooo#",
  "#ooooooooooo#",
  ".###########.",
]);

/** Icons that fit inside the thought bubble (at most 11×7). */
export const WISH_ICONS: Record<"meal" | "snack" | "play" | "clean" | "pet", Bitmap> = {
  meal: bitmap(["...#.#...", "..#.#....", "..+o+o+..", ".+o+o+o+.", "#########", ".#+++++#.", "..#####.."]),
  snack: bitmap([".#.", "#+#", "#o#", "#+#", "#o#", "#+#", ".#."]),
  play: bitmap(["..###..", ".#.#.#.", "#..#..#", "#######", "#..#..#", ".#.#.#.", "..###.."]),
  clean: bitmap(["......#", ".....#.", "....#..", "..###..", ".####..", "#####..", "#.#.#.."]),
  pet: bitmap([".##.##.", "#######", "#######", ".#####.", "..###..", "...#..."]),
};

// --- The new egg and the Meadow.

/** The next egg, waiting in a little nest. */
export const NEST_EGG_ROWS = ["..###..", ".#ooo#.", "#oo+oo#", "#o+ooo#", "#ooo+o#", "+#ooo#+", "#+#+#+#", ".#####."];
export const nestEgg = bitmap(NEST_EGG_ROWS);

/** Grass and flowers, each swaying between two frames. */
export const PLANTS = [
  [bitmap(["#..#.", ".#.#.", ".##.#"]), bitmap([".#..#", ".#.#.", "#.##."])],
  [bitmap(["+.+", ".+."]), bitmap([".+.+", "..+."])],
  [bitmap([".#.", "#o#", ".#.", ".+.", ".++"]), bitmap(["..#.", ".#o#", "..#.", ".+..", ".++."])],
  [bitmap(["#.#", "###", ".+.", "++."]), bitmap(["#.#", "###", ".+.", ".++"])],
];
export const butterfly = [bitmap(["##.##", "#+#+#", ".###.", ".#.#."]), bitmap([".#.#.", ".###.", ".###.", "..#.."])];
export const bigCloud = bitmap(["....###.....", "..##ooo##...", ".#ooooooo##.", "#oooooooooo#", ".##########."]);
export const sun = bitmap(["...#...", ".#...#.", "..###..", "#.###.#", "..###..", ".#...#.", "...#..."]);
export const moon = bitmap([".###..", "..###.", "...###", "...###", "..###.", ".###.."]);

/** A paw at its cheek, for washing its face. */
export const paw = bitmap([".##.", "#oo#", "#oo#", ".##."]);

// --- Need cues.

/** Tiny badges for the top corner of the screen. */
export const NEED_BADGES = {
  hungry: bitmap(["..#.#", ".#.#.", "#####", "#+++#", ".###."]),
  bored: bitmap([".###.", "#.#.#", "#####", "#.#.#", ".###."]),
  tired: bitmap(["......", "#####.", "#+..##", "#+..##", "#####."]),
};

/** A tummy rumble beside Hammi's belly, two frames. */
export const rumble = [bitmap(["#.#.", ".#.#"]), bitmap([".#.#", "#.#."])];

// --- Mini-games.

export const pebble = bitmap([".###.", "#o++#", "#####"]);
export const arrows = bitmap(["..#...#..", ".#.....#.", "#.......#", ".#.....#.", "..#...#.."]);

/** A plain copy of a body frame to draw a face into. */
export function bodyFrame(body: Body, i: number): Bitmap {
  return clone(body.frames[i % body.frames.length]);
}
