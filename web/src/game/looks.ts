import type { Form, Fur, PetView, SecretForm } from "../types";

type Look<T> = { id: T; name: string; hint: string };

/** Every form in the album, with a hint for the ones nobody has met yet. */
export const FORMS: Look<Form | SecretForm>[] = [
  { id: "chonky", name: "Chonky", hint: "Never says no to seconds" },
  { id: "zoomy", name: "Zoomy", hint: "Can't sit still" },
  { id: "fluffy", name: "Fluffy", hint: "Likes a spotless home" },
  { id: "snuggly", name: "Snuggly", hint: "Would rather be held" },
  { id: "blossom", name: "Blossom", hint: "Grows on a little of everything" },
  { id: "dreamy", name: "Dreamy", hint: "Loves a proper goodnight" },
  { id: "curious", name: "Curious", hint: "What does this one taste like?" },
  { id: "starry", name: "Starry", hint: "Believes in wishes" },
];

/** `original` is a pet without a fur colour: from before there were colours, or from a very lucky egg. */
export const FURS: Look<Fur | "original">[] = [
  { id: "honey", name: "Honey", hint: "Warm and golden" },
  { id: "snow", name: "Snow", hint: "Hard to spot in winter" },
  { id: "cocoa", name: "Cocoa", hint: "Goes well with milk" },
  { id: "marmalade", name: "Marmalade", hint: "Stripy, like good toast" },
  { id: "cookie", name: "Cookie", hint: "Dipped in cream, and rare" },
  { id: "midnight", name: "Midnight", hint: "Wears its own stars, and very rare" },
  { id: "original", name: "Original", hint: "The very first of its kind" },
];

export const formOf = (p: Pick<PetView, "form" | "secretForm">) => p.secretForm ?? p.form;
export const furOf = (p: Pick<PetView, "fur">) => p.fur ?? "original";
