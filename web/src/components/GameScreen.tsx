import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { flushSync } from "react-dom";
import { api, ApiError, refusal, UnauthorizedError } from "../api";
import { GAMES } from "../game/games/common";
import { formOf } from "../game/looks";
import { Scene } from "../game/scene";
import { treasureName, withArticle } from "../game/treasures";
import { loadWelcome, saveWelcome, sawFirst, setSawFirst, type Session } from "../storage";
import { needsOf } from "../needs";
import { timeAgo } from "../time";
import type { ActionType, FoodId, Friends, GameId, PetView, TreasureId } from "../types";
import { HEART_ROWS, NEST_EGG_ROWS } from "../game/sprites";
import { Album } from "./Album";
import { Device, ICONS, type ButtonId } from "./Device";
import { EggSheet } from "./EggSheet";
import { AskSheet } from "./Friends";
import { GearIcon, PixelArt, PixelIcon } from "./Icons";
import { LogPanel } from "./LogPanel";
import { Meadow } from "./Meadow";
import { Settings } from "./Settings";
import { TreasureBox } from "./TreasureBox";

const POLL_MS = 5000;
// The treasure appears on the LCD after the lid pops; the message follows it.
const GIFT_MESSAGE_DELAY_MS = 1400;
const NEWS_MS = 12_000;
/** A pet grows up at 4 days. Whoever opens the app until this age still gets to see that it is a new form. */
const NEW_FORM_DAYS = 7;

const KEYS: Record<string, ButtonId> = {
  ArrowLeft: "A",
  ArrowRight: "B",
  ArrowUp: "B",
  " ": "B",
  Enter: "B",
  Escape: "C",
};

type Props = {
  session: Session;
  onLogout: () => void;
};
type Panel = "log" | "treasures" | "album" | null;
type Question = { line: ReactNode; title: ReactNode; asksThem?: boolean; answer: (yes: boolean) => Promise<Friends> };

function disabledFor(pet: PetView | null): boolean[] {
  return ICONS.map(({ id }) => {
    if (!pet) return id !== "stats" && id !== "log";
    if (pet.stage === "egg") return !["pet", "stats", "log"].includes(id);
    if (pet.asleep) return ["meal", "snack", "play"].includes(id);
    return false;
  });
}

export function GameScreen({ session, onLogout }: Props) {
  const scene = useMemo(() => new Scene(), []);
  const [pet, setPet] = useState<PetView | null>(null);
  const [selected, setSelected] = useState(-1);
  const [panel, setPanel] = useState<Panel>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [showEgg, setShowEgg] = useState(false);
  const [inMeadow, setInMeadow] = useState(false);
  /** The name of a pet that just moved to the Meadow. */
  const [moved, setMoved] = useState<string | null>(null);
  /** The name of a pet that just became a big sibling. */
  const [sibling, setSibling] = useState<string | null>(null);
  /** Set for a while when the pet is the household's first of its form. */
  const [firstForm, setFirstForm] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [gift, setGift] = useState<{ item: TreasureId; isNew: boolean; from: string; visitor: boolean } | null>(null);
  /** Until Settings has been opened once. */
  const [welcome, setWelcome] = useState(loadWelcome);
  const [hint, setHint] = useState<GameId | null>(null);
  const [friends, setFriends] = useState<Friends | null>(null);
  /** The question that is open, which stays the same whatever arrives meanwhile. */
  const [asking, setAsking] = useState<Question | null>(null);
  const busy = useRef(false);
  const latestPet = useRef<PetView | null>(null);
  const meadowButton = useRef<HTMLButtonElement>(null);
  const petName = pet?.name ?? "Hammi";

  useEffect(() => {
    scene.onHint = setHint;
    return () => {
      scene.onHint = undefined;
    };
  }, [scene]);

  const fail = useCallback(
    (e: unknown) => {
      if (e instanceof UnauthorizedError) onLogout();
      else setToast(refusal(e) ?? "Can't reach home right now. Try again in a moment.");
    },
    [onLogout],
  );

  const update = useCallback(
    (state: PetView) => {
      const last = latestPet.current;
      // An answer from before the pet moved to the Meadow, arriving late.
      if (last && state.id < last.id) return;
      if (last && state.id > last.id) {
        const stayed = state.housemate?.id === last.id;
        setSibling(stayed ? last.name : null);
        setMoved(stayed ? (last.housemate?.name ?? null) : last.name);
        setFirstForm(false);
        setShowEgg(false);
        setGift(null);
      }
      latestPet.current = state;
      scene.setPet(state);
      setPet(state);
    },
    [scene],
  );

  const refresh = useCallback(async () => {
    const before = latestPet.current;
    try {
      const state = await api.state(session.token);
      // While this was under way an action was answered, and this may be from before it.
      if (latestPet.current === before) update(state);
      setToast(null);
    } catch (e) {
      fail(e);
    }
  }, [session.token, update, fail]);

  useEffect(() => {
    refresh();
    const id = setInterval(() => {
      if (document.visibilityState === "visible") refresh();
    }, POLL_MS);
    const onVisible = () => {
      if (document.visibilityState === "visible") refresh();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      clearInterval(id);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [refresh]);

  // On opening the app and Settings. Nothing about friends is in a hurry.
  useEffect(() => {
    const load = () => {
      if (document.visibilityState === "visible") api.friends(session.token).then(setFriends, () => undefined);
    };
    load();
    document.addEventListener("visibilitychange", load);
    return () => document.removeEventListener("visibilitychange", load);
  }, [session.token, showSettings]);

  useEffect(() => {
    if (!gift && !moved && !sibling && !firstForm) return;
    const id = setTimeout(() => {
      setGift(null);
      setMoved(null);
      setSibling(null);
      setFirstForm(false);
    }, NEWS_MS);
    return () => clearTimeout(id);
  }, [gift, moved, sibling, firstForm]);

  const newAdult = pet?.stage === "adult" && pet.ageDays < NEW_FORM_DAYS ? pet.id : null;
  useEffect(() => {
    if (newAdult === null || sawFirst(newAdult)) return;
    api
      .album(session.token)
      .then(({ pets }) => {
        const grown = pets.find((p) => p.id === newAdult);
        if (!grown || latestPet.current?.id !== newAdult) return;
        setSawFirst(newAdult);
        if (pets.some((p) => p.id !== newAdult && formOf(p) === formOf(grown))) return;
        scene.react("grow");
        setFirstForm(true);
      })
      // The next visit tries again.
      .catch(() => undefined);
  }, [newAdult, scene, session.token]);

  const act = useCallback(
    async (petId: number, type: ActionType, extra?: { won: number; game: GameId } | { food: FoodId }) => {
      if (busy.current) return;
      busy.current = true;
      try {
        const res = await api.action(session.token, petId, type, extra);
        if (latestPet.current && res.state.id < latestPet.current.id) return;
        scene.applyAction(res.state, res.reaction, type, extra && "food" in extra ? extra.food : undefined);
        update(res.state);
        setToast(null);
      } catch (e) {
        if (e instanceof ApiError && e.status === 409) {
          await refresh();
          setToast(e.message);
        } else fail(e);
      } finally {
        busy.current = false;
      }
    },
    [scene, session.token, fail, update, refresh],
  );

  const hug = async (housemate?: number) => {
    if (busy.current || !pet || scene.mode === "game") return;
    busy.current = true;
    try {
      const state = await api.hug(session.token, pet.id, housemate);
      update(state);
      scene.setMode("idle");
      scene.react("hug");
      setToast(null);
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        await refresh();
        setToast(e.message);
      } else fail(e);
    } finally {
      busy.current = false;
    }
  };

  /** Takes over from the sitter. Anything else someone does has the same effect. */
  const back = async () => {
    if (busy.current || scene.mode === "game") return;
    busy.current = true;
    try {
      update(await api.back(session.token));
      scene.setMode("idle");
      scene.react("happy");
      setToast(null);
    } catch (e) {
      fail(e);
    } finally {
      busy.current = false;
    }
  };

  /** Today's own gift comes first, then the present that a visitor left. */
  const openGift = useCallback(async () => {
    const pet = latestPet.current;
    if (busy.current || !pet) return;
    const visitor = pet.giftAvailable ? null : pet.presentFrom;
    busy.current = true;
    try {
      const res = await (visitor ? api.openPresent(session.token) : api.gift(session.token, pet.id));
      if (latestPet.current && res.state.id < latestPet.current.id) return;
      scene.applyGift(res.state, res.item, res.isNew, visitor !== null);
      update(res.state);
      setToast(null);
      setTimeout(() => {
        if (latestPet.current?.id === res.state.id) setGift({ item: res.item, isNew: res.isNew, from: visitor ?? pet.name, visitor: visitor !== null });
      }, GIFT_MESSAGE_DELAY_MS);
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) {
        await refresh();
        if (visitor) setToast(e.message);
      } else fail(e);
    } finally {
      busy.current = false;
    }
  }, [scene, session.token, fail, update, refresh]);

  /** Returns what went wrong, if anything. */
  const changeHousemate = async (id: number | null): Promise<string | null> => {
    try {
      update(await api.changeHousemate(session.token, id, pet?.housemate?.id ?? null));
      return null;
    } catch (e) {
      if (e instanceof UnauthorizedError) onLogout();
      else await api.state(session.token).then(update, () => undefined);
      return refusal(e) ?? "Couldn't reach home. Try again in a moment.";
    }
  };

  const acceptEgg = async (petId: number, name: string, stays: boolean): Promise<string | null> => {
    try {
      update(await api.acceptEgg(session.token, petId, name, stays, pet?.housemate?.id ?? null));
    } catch (e) {
      if (e instanceof UnauthorizedError) onLogout();
      else if (e instanceof ApiError && e.status === 409) {
        setShowEgg(false);
        await refresh();
        setToast(e.message);
      } else {
        // The answer can get lost after the egg started. Then the new state shows it and closes the sheet.
        await api.state(session.token).then(update, () => undefined);
        if (latestPet.current?.id === petId) return refusal(e) ?? "Couldn't start the egg. Try again in a moment.";
      }
    }
    return null;
  };

  const activate = (i: number) => {
    setSelected(i);
    if (scene.mode === "game") return;
    const id = ICONS[i].id;
    if (id === "stats") return scene.setMode(scene.mode === "stats" ? "idle" : "stats");
    if (id === "log") return setPanel((p) => (p === "log" ? null : "log"));
    scene.setMode("idle");
    if (!pet) return;
    if (id === "play") {
      if (pet.stage === "egg") return scene.react("egg");
      if (pet.asleep) return scene.react("asleep");
      return scene.openPicker((won, game) => act(pet.id, "play", { won, game }));
    }
    // An egg or a sleeping Hammi can't eat; send it as before so Hammi reacts.
    if ((id === "meal" || id === "snack") && pet.stage !== "egg" && !pet.asleep)
      return scene.openFoodPicker(id, (food) => act(pet.id, id, { food }));
    act(pet.id, id);
  };

  const press = (b: ButtonId, down: boolean) => {
    if (scene.mode === "picker" || scene.mode === "game") return scene.input(b, down);
    if (!down) return;
    if (b === "A" && scene.mode === "stats") return scene.nextStatsPage(true);
    if (b === "A") return setSelected((s) => (s + 1) % ICONS.length);
    if (b === "B") {
      if (scene.mode === "stats") return scene.setMode("idle");
      if (selected >= 0) activate(selected);
      return;
    }
    if (scene.mode === "stats") return scene.setMode("idle");
    if (panel) return setPanel(null);
    setSelected(-1);
  };

  const touchScreen = (fx: number, fy: number, down: boolean) => {
    if (scene.mode === "picker" || scene.mode === "game") return scene.touch(fx, fy, down);
    if (!down) return;
    if (scene.mode === "stats") return scene.nextStatsPage(false) || scene.setMode("idle");
    if (scene.hitsPresent(fx, fy)) return openGift();
    if (scene.hitsEgg(fx, fy)) return setShowEgg(true);
    if (scene.hitsHousemate(fx, fy)) return hug(pet?.housemate?.id);
    if (pet) act(pet.id, "pet");
  };

  // Arrow keys, space and escape work as the buttons on a keyboard.
  const pressRef = useRef(press);
  pressRef.current = press;
  useEffect(() => {
    const handle = (down: boolean) => (e: KeyboardEvent) => {
      const button = KEYS[e.key];
      const target = e.target as HTMLElement | null;
      if (!button || inMeadow || document.querySelector("dialog[open]") || target?.closest("input, textarea, button")) return;
      if (down && e.repeat) return e.preventDefault();
      e.preventDefault();
      pressRef.current(button, down);
    };
    const onDown = handle(true);
    const onUp = handle(false);
    window.addEventListener("keydown", onDown);
    window.addEventListener("keyup", onUp);
    return () => {
      window.removeEventListener("keydown", onDown);
      window.removeEventListener("keyup", onUp);
    };
  }, [inMeadow]);

  const openSettings = () => {
    setShowSettings(true);
    setWelcome(false);
    saveWelcome(false);
  };

  const leaveMeadow = useCallback(() => {
    flushSync(() => setInMeadow(false));
    meadowButton.current?.focus();
  }, []);
  const closeEgg = useCallback(() => setShowEgg(false), []);

  const latest = pet?.events[0];
  const wished = pet?.wish && !pet.asleep ? ICONS.findIndex((i) => i.id === pet.wish) : -1;
  const needs = needsOf(pet);
  const needDots = ICONS.map(({ id }) => {
    if (id === "meal" && needs.hungry) return `${petName} is hungry`;
    if (id === "play" && needs.bored) return `${petName} is bored`;
    // Cleaning works while the pet sleeps, so this dot stays.
    if (id === "clean" && pet && pet.stage !== "egg" && pet.poops > 0) return "the cage needs a tidy";
    return null;
  });

  // One question about friends at a time, for as long as nobody has answered it.
  const request = friends?.requests[0];
  const question: Question | null = request
    ? {
        line: (
          <>
            <bdi>{request.name}</bdi> would like to be friends
          </>
        ),
        title: (
          <>
            Be friends with <bdi>{request.name}</bdi>?
          </>
        ),
        answer: (yes) => api.answerFriend(session.token, request.id, yes),
      }
    : friends?.ask
      ? {
          line: "Be friends with whoever gave you the egg?",
          title: "Ask whoever gave you the egg to be friends?",
          asksThem: true,
          answer: (yes) => api.askFriend(session.token, yes),
        }
      : null;

  if (inMeadow)
    return (
      <Meadow
        token={session.token}
        petName={petName}
        away={pet?.visitor?.id}
        housemate={pet?.housemate ?? undefined}
        onHousemate={changeHousemate}
        onClose={leaveMeadow}
        onUnauthorized={onLogout}
      />
    );

  return (
    <main className="game">
      <button type="button" ref={meadowButton} className="corner to-meadow" onClick={() => setInMeadow(true)}>
        <PixelIcon id="meadow" />
        <span>Meadow</span>
      </button>
      <button type="button" className="corner gear" aria-label="Settings" onClick={openSettings}>
        <GearIcon />
      </button>
      {pet?.celebration && (
        <p className="banner" role="status">
          {pet.celebration.text}
        </p>
      )}
      <Device
        scene={scene}
        petName={petName}
        selected={selected}
        disabled={disabledFor(pet)}
        wished={wished}
        needs={needDots}
        onIcon={activate}
        onButton={press}
        onLcdTouch={touchScreen}
      />
      <div className="below" aria-live="polite">
        {hint && (
          <p className="hint">
            <strong>{GAMES.find((g) => g.id === hint)?.title}</strong>{" "}
            {GAMES.find((g) => g.id === hint)?.howTo(petName)}
          </p>
        )}
        {welcome && (
          <p className="hint">
            Welcome! Look in{" "}
            <button type="button" className="link inline" onClick={openSettings}>
              Settings
            </button>{" "}
            for your household's code and invite link. The code gets you back in on another device.
          </p>
        )}
        {sibling && (
          <p className="gift-result">
            {sibling} is a big sibling now!
          </p>
        )}
        {moved && (
          <p className="gift-result">
            {moved} is in the Meadow, and can come home whenever you like.{" "}
            <button type="button" className="link inline" onClick={() => setInMeadow(true)}>
              Visit
            </button>
          </p>
        )}
        {firstForm && pet && (
          <p className="gift-result">
            {petName} is your first {formOf(pet)} hamster!{" "}
            <button type="button" className="link inline" onClick={() => setPanel("album")}>
              See album
            </button>
          </p>
        )}
        {pet?.sitter && (
          <div className="visit">
            <p className="caption">
              {pet.sitter} is looking after {petName}. No hurry!
            </p>
            <button type="button" className="chip hug" onClick={back}>
              I'm back
            </button>
          </div>
        )}
        {pet?.visitor && (
          <div className="visit">
            <p className="caption">
              <bdi>{pet.visitor.name}</bdi>
              {pet.visitor.from ? (
                <>
                  {" "}
                  from <bdi>{pet.visitor.from}</bdi> is visiting
                </>
              ) : (
                " is visiting from the Meadow"
              )}
            </p>
            <button type="button" className="chip hug" aria-label={`Hug ${pet.visitor.name}`} onClick={() => hug()}>
              <PixelArt rows={HEART_ROWS} />
              Hug
            </button>
          </div>
        )}
        {pet?.housemate && (
          <div className="visit">
            <p className="caption">
              <bdi>{pet.housemate.name}</bdi>
              {pet.stage === "egg"
                ? " is keeping the egg warm"
                : pet.asleep
                  ? " is having a nap too"
                  : pet.visitor || pet.sitter
                    ? " is making room for the visit"
                    : pet.stage === "adult"
                      ? " lives here too, on the right"
                      : " lives here too"}
            </p>
            {pet.stage !== "egg" && !pet.asleep && !pet.visitor && !pet.sitter && (
              <button type="button" className="chip hug" aria-label={`Hug ${pet.housemate.name}`} onClick={() => hug(pet.housemate!.id)}>
                <PixelArt rows={HEART_ROWS} />
                Hug
              </button>
            )}
          </div>
        )}
        {gift ? (
          <p className="gift-result">
            {gift.from} {gift.visitor ? "brought" : "found"} you {withArticle(treasureName(gift.item))}!{gift.isNew && <span className="new">New!</span>}{" "}
            <button type="button" className="link inline" onClick={() => setPanel("treasures")}>
              See treasure box
            </button>
          </p>
        ) : (
          pet &&
          pet.stage !== "egg" &&
          (pet.giftAvailable || pet.presentFrom) && (
            <button type="button" className="gift-button" onClick={openGift}>
              <span className="badge" aria-hidden="true" />
              {pet.giftAvailable ? `A gift from ${petName}!` : `${pet.presentFrom} left a present!`} Open it
            </button>
          )
        )}
        <p className="caption">
          {toast ??
            (latest ? (
              <>
                {latest.text} <span className="muted">· {timeAgo(latest.at)}</span>
              </>
            ) : (
              " "
            ))}
        </p>
        {pet?.eggOffered && (
          <button type="button" className="egg-line" onClick={() => setShowEgg(true)}>
            <PixelArt rows={NEST_EGG_ROWS} />A new egg is here, whenever you like
          </button>
        )}
        {question && (
          <button type="button" className="egg-line" onClick={() => setAsking(question)}>
            <span>{question.line}</span>
          </button>
        )}
      </div>
      {panel === "log" && pet && (
        <LogPanel
          petName={petName}
          events={pet.events}
          onClose={() => setPanel(null)}
          onTreasures={() => setPanel("treasures")}
          onAlbum={() => setPanel("album")}
        />
      )}
      {panel === "album" && <Album token={session.token} onClose={() => setPanel(null)} onUnauthorized={onLogout} />}
      {panel === "treasures" && (
        <TreasureBox token={session.token} petName={petName} onClose={() => setPanel(null)} onUnauthorized={onLogout} />
      )}
      {showEgg && pet?.eggOffered && (
        <EggSheet
          key={pet.housemate?.id}
          petName={petName}
          housemate={pet.housemate?.name}
          onAccept={(name, stays) => acceptEgg(pet.id, name, stays)}
          onClose={closeEgg}
        />
      )}
      {asking && (
        <AskSheet
          title={asking.title}
          asksThem={asking.asksThem}
          onAnswer={async (yes) => {
            setFriends(await asking.answer(yes));
            setAsking(null);
          }}
          onLogout={onLogout}
          onClose={() => setAsking(null)}
        />
      )}
      {showSettings && (
        <Settings
          session={session}
          pet={pet}
          friends={friends}
          onFriends={setFriends}
          onRenamed={update}
          onSitter={(state) => {
            update(state);
            scene.setMode("idle");
            setShowSettings(false);
          }}
          onLogout={onLogout}
          onClose={() => setShowSettings(false)}
        />
      )}
    </main>
  );
}
