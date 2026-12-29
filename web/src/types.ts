export type Stage = "egg" | "baby" | "kid" | "adult";
export type Form = "chonky" | "zoomy" | "fluffy" | "snuggly";
/** Shown instead of the form. */
export type SecretForm = "blossom" | "dreamy" | "curious" | "starry";
export type Fur = "honey" | "snow" | "cocoa" | "marmalade" | "cookie" | "midnight";
export type Mood = "happy" | "okay" | "sad";

export type PetEvent = { at: string; who: string; text: string };

export type Household = {
  name: string;
  code: string;
  /** For the link that lets someone start a household of their own. */
  startKey: string;
};
/** What someone with the code may see before logging in. */
export type Invited = Pick<Household, "name" | "code"> & { members: string[] };

/** Another household. `id` is the friendship's. */
export type Friend = { id: string; name: string };
export type Friends = {
  /** For the household's friend link. */
  key: string;
  friends: Friend[];
  /** Households that would like to be friends. */
  requests: Friend[];
  /** Whether to ask if they want to be friends with whoever gave them the egg. */
  ask: boolean;
};
/** Whose friend link it is. */
export type FriendLink = { name: string; is: "new" | "friends" | "own" };

export type PetView = {
  id: number;
  name: string;
  stage: Stage;
  form: Form | null;
  secretForm: SecretForm | null;
  /** Null in an egg, and for a pet from before there were colours, which looks like honey. */
  fur: Fur | null;
  /** From someone in the Meadow, once it shows: a patch in this colour over one ear. */
  patch: Fur | null;
  /** The patch is the grey of a pet without a colour; `patch` then names a colour for older versions of the app. */
  greyPatch?: boolean;
  /** From someone in the Meadow, once it shows: the habit that goes with this form. */
  habit: Form | null;
  hatchesAt: string | null;
  ageDays: number;
  fullness: number;
  fun: number;
  energy: number;
  poops: number;
  asleep: boolean;
  /** Woken up past its sleep: awake but yawny, and dozes off again if left alone. */
  groggy: boolean;
  lightsOff: boolean;
  mood: Mood;
  serverTime: string;
  events: PetEvent[];
  wish: Wish | null;
  celebration: Celebration | null;
  giftAvailable: boolean;
  favouriteFood: FoodId | null;
  /** A new egg is waiting, whenever the household wants it. */
  eggOffered: boolean;
  /** Who is here right now. */
  visitor: Visitor | null;
  /** A former pet that lives here too. It needs nothing. */
  housemate: PetCard | null;
  /** The name of a visitor whose present nobody has opened yet. */
  presentFrom: string | null;
  /** Who looks after the pet while everyone is away. It needs nothing until someone does something. */
  sitter: string | null;
};

/** Someone from the Meadow, or a friend's pet: then `from` is what its household is called, `stage` is set and `id` is 0. */
export type Visitor = Pick<PetView, "id" | "name" | "form" | "secretForm" | "fur" | "patch" | "greyPatch"> & { stage?: Stage; from?: string };

/** A pet that has hatched, now or before. */
export type PetCard = Pick<PetView, "id" | "name" | "form" | "secretForm" | "fur" | "patch" | "greyPatch" | "favouriteFood"> & {
  hatchedAt: string;
  /** When it moved to the Meadow; null for the pet at home. */
  movedAt: string | null;
};

/** A former pet, living in the Meadow or at home as the housemate. */
export type MeadowPet = PetCard & { movedAt: string };

export type FoodId = "seeds" | "carrot" | "corn" | "sunflower" | "strawberry" | "peanut";
export type Wish = "meal" | "snack" | "play" | "clean" | "pet";
export type Celebration = { kind: "birthday" | "special"; text: string };

export type ActionType = "meal" | "snack" | "play" | "clean" | "pet" | "lights";
export type GameId = "leftright" | "catch" | "jump";

export type TreasureId =
  | "acorn"
  | "sunflower"
  | "pebble"
  | "clover"
  | "feather"
  | "button"
  | "shell"
  | "ribbon"
  | "star"
  | "key"
  | "berry"
  | "leaf"
  | "marble"
  | "bell"
  | "heartstone"
  | "crown"
  | "mushroom"
  | "teacup"
  | "pinwheel"
  | "lantern"
  | "daisychain"
  | "pinecone"
  | "nest"
  | "dandelion";

export type FoundTreasure = { item: TreasureId; count: number; firstFoundBy: string; firstFoundAt: string };
/** A treasure in the Meadow; `x` and `y` are thousandths of the way from left to right and from the horizon to the front. */
export type Decoration = { item: TreasureId; x: number; y: number };
export type GiftResult = { item: TreasureId; isNew: boolean; state: PetView };

export type Reaction =
  | "delighted"
  | "favourite"
  | "yum"
  | "full"
  | "happy"
  | "clean"
  | "nothing"
  | "love"
  | "lights_on"
  | "lights_off"
  | "asleep"
  | "yawn"
  | "egg";
