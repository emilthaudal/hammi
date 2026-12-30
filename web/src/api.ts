import { TREASURES } from "./game/treasures";
import type { ActionType, Decoration, FoodId, FoundTreasure, FriendLink, Friends, GameId, GiftResult, Household, Invited, MeadowPet, PetCard, PetEvent, PetView, Reaction, TreasureId } from "./types";

export class UnauthorizedError extends Error {
  constructor() {
    super("Unauthorized");
  }
}

export class ApiError extends Error {
  constructor(
    public status: number,
    message: string,
  ) {
    super(message);
  }
}

/** The server's own words, when it refused what was typed. */
export function refusal(e: unknown): string | null {
  return e instanceof ApiError && (e.status === 400 || e.status === 429) ? e.message : null;
}

/** What to say when a start link wasn't accepted. */
export function startError(e: unknown): string {
  return e instanceof UnauthorizedError ? "This link doesn't work any more. Ask for a new one." : codeError(e);
}

/** What to say when a code wasn't accepted. */
export function codeError(e: unknown): string {
  if (e instanceof UnauthorizedError) return "That code doesn't match a household. Check it and try again.";
  return refusal(e) ?? "Couldn't reach Hammi. Try again.";
}

/** What to say when something about friends didn't work. */
export function friendError(e: unknown): string {
  return e instanceof ApiError && e.status < 500 ? e.message : "Couldn't reach Hammi. Try again.";
}

declare global {
  interface Window {
    /** The state that public/early.js already asked for. */
    early?: { token: string; state: Promise<Response> };
  }
}

type RequestOptions = { method?: string; body?: unknown; token?: string | null; sent?: Promise<Response> };

async function request<T>(path: string, { method = "GET", body, token, sent }: RequestOptions = {}): Promise<T> {
  const headers: Record<string, string> = {};
  if (body !== undefined) headers["Content-Type"] = "application/json";
  if (token) headers.Authorization = `Bearer ${token}`;

  const send = () =>
    fetch(path, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  const res = await (sent?.catch(send) ?? send());
  if (res.status === 401) throw new UnauthorizedError();
  if (!res.ok) {
    const text = await res.text().catch(() => "");
    throw new ApiError(res.status, text || res.statusText);
  }
  if (res.status === 204) return undefined as T;
  const type = res.headers.get("content-type") ?? "";
  return (type.includes("application/json") ? res.json() : res.text()) as Promise<T>;
}

export const api = {
  /** The household with this code, and who is in it. */
  code: (code: string) => request<Invited>("/api/code", { method: "POST", body: { code } }),

  login: (passcode: string, name: string) =>
    request<{ token: string; name: string }>("/api/login", { method: "POST", body: { passcode, name } }),

  /** Throws when a start link doesn't work, or was used too often today. */
  checkStart: (key: string) => request<void>("/api/start/check", { method: "POST", body: { key } }),

  /** Starts a household with the key from a start link. Asking again with the same `token` never makes a second one. */
  start: (start: { key: string; token: string; household: string; name: string; egg: string; tz: string }) =>
    request<{ token: string; name: string }>("/api/start", { method: "POST", body: start }),

  state: (token: string) => {
    const early = window.early;
    window.early = undefined;
    return request<PetView>("/api/state", { token, sent: early?.token === token ? early.state : undefined });
  },

  /** `pet` is the pet it is meant for. Throws ApiError with status 409 when that one has moved to the Meadow. */
  action: (token: string, pet: number, type: ActionType, extra?: { won: number; game: GameId } | { food: FoodId }) =>
    request<{ state: PetView; reaction: Reaction }>("/api/action", {
      method: "POST",
      token,
      body: { type, pet, ...extra },
    }),

  /** Throws ApiError with status 409 when today's gift was already claimed, or `pet` has moved to the Meadow. */
  gift: (token: string, pet: number) => request<GiftResult>("/api/gift", { method: "POST", token, body: { pet, known: TREASURES.length } }),

  /** Lets `pet` hug its visitor, or this housemate. Throws ApiError with status 409 when that one has just left. */
  hug: (token: string, pet: number, housemate?: number) =>
    request<PetView>("/api/hug", { method: "POST", token, body: { pet, housemate } }),

  /** Asks the sitter to come now. Throws ApiError with status 409 for an egg. */
  callSitter: (token: string) => request<PetView>("/api/sitter", { method: "POST", token }),

  /** Takes over from the sitter. */
  back: (token: string) => request<PetView>("/api/back", { method: "POST", token }),

  /** Opens what a visitor left. Throws ApiError with status 409 when someone else already did. */
  openPresent: (token: string) => request<GiftResult>("/api/present", { method: "POST", token }),

  treasures: (token: string) => request<{ items: FoundTreasure[] }>("/api/treasures", { token }),

  rename: (token: string, pet: number, name: string) =>
    request<PetView>("/api/rename", { method: "POST", token, body: { pet, name } }),

  /** Starts a new egg. `pet` stays at home with it, or moves to the Meadow. Throws ApiError with status 409 when someone else just did. */
  acceptEgg: (token: string, pet: number, name: string, stays: boolean, housemate: number | null) =>
    request<PetView>("/api/egg/start", { method: "POST", token, body: { pet, name, stays, housemate } }),

  /** Who lives at home from now on, if anyone. Throws ApiError with status 409 when it isn't `insteadOf` who does now. */
  changeHousemate: (token: string, pet: number | null, insteadOf: number | null) =>
    request<PetView>("/api/housemate", { method: "POST", token, body: { pet, insteadOf } }),

  /** Everyone the household has raised, first one first. */
  album: (token: string) => request<{ pets: PetCard[] }>("/api/album", { token }),

  meadow: (token: string) => request<{ pets: MeadowPet[]; decorations: Decoration[] }>("/api/meadow", { token }),

  /** Places or moves a treasure in the Meadow, or takes it back when `at` is null. */
  decorate: (token: string, item: TreasureId, at: [x: number, y: number] | null) =>
    request<{ decorations: Decoration[] }>("/api/decorate", { method: "POST", token, body: { item, at } }),

  meadowDiary: (token: string, pet: number) => request<{ events: PetEvent[] }>(`/api/meadow/${pet}`, { token }),

  meadowCuddle: (token: string, pet: number) =>
    request<{ events: PetEvent[] }>(`/api/meadow/${pet}/cuddle`, { method: "POST", token }),

  household: (token: string) => request<Household>("/api/household", { token }),

  renameHousehold: (token: string, name: string) =>
    request<Household>("/api/household", { method: "POST", token, body: { name } }),

  friends: (token: string) => request<Friends>("/api/friends", { token }),

  /** Whose friend link this is. Throws ApiError with status 404 when it doesn't work. */
  checkFriend: (token: string, key: string) => request<FriendLink>("/api/friends/check", { method: "POST", token, body: { key } }),

  befriend: (token: string, key: string) => request<Friends>("/api/friends", { method: "POST", token, body: { key } }),

  /** Whether to ask the household that gave them the egg. */
  askFriend: (token: string, yes: boolean) => request<Friends>("/api/friends/ask", { method: "POST", token, body: { yes } }),

  answerFriend: (token: string, id: string, yes: boolean) =>
    request<Friends>("/api/friends/answer", { method: "POST", token, body: { id, yes } }),

  endFriendship: (token: string, id: string) => request<Friends>("/api/friends/end", { method: "POST", token, body: { id } }),

  pushKey: () => request<{ publicKey: string }>("/api/push/key"),

  subscribe: (token: string, subscription: PushSubscriptionJSON) =>
    request<void>("/api/push/subscribe", { method: "POST", token, body: subscription }),

  unsubscribe: (token: string, endpoint: string) =>
    request<void>("/api/push/unsubscribe", { method: "POST", token, body: { endpoint } }),
};
