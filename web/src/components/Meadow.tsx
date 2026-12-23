import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { api, UnauthorizedError } from "../api";
import { foodById } from "../game/foods";
import { formOf } from "../game/looks";
import { MeadowScene } from "../game/meadow";
import { TREASURES } from "../game/treasures";
import { DATES } from "../time";
import type { MeadowPet, PetEvent, TreasureId } from "../types";
import { PixelArt } from "./Icons";
import { DiaryList } from "./LogPanel";
import { DecorationHandle, MeadowLcd } from "./MeadowLcd";
import { Sheet } from "./Sheet";
import { useDecorations } from "./useDecorations";

/** `away` is the pet that is out visiting. */
type Props = { token: string; petName: string; away?: number; onClose: () => void; onUnauthorized: () => void };

const OFFLINE = "Couldn't reach the Meadow. Try again in a moment.";

/** Where the household's former pets live. */
export function Meadow({ token, petName, away, onClose, onUnauthorized }: Props) {
  const [pets, setPets] = useState<MeadowPet[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [status, setStatus] = useState<string | null>("Walking over…");
  const [selected, setSelected] = useState<number | null>(null);
  const [diary, setDiary] = useState<PetEvent[] | null>(null);
  /** What the treasure box holds, while decorating. */
  const [owned, setOwned] = useState<TreasureId[] | null>(null);
  /** The treasure that was touched last. */
  const [held, setHeld] = useState<TreasureId | null>(null);
  const busy = useRef(false);
  const page = useRef<HTMLElement>(null);
  const decorateButton = useRef<HTMLButtonElement>(null);
  const scene = useMemo(() => new MeadowScene(pets), [pets]);
  scene.away = away ?? null;
  scene.held = held;
  const report = useCallback(
    (e: unknown) => {
      if (e instanceof UnauthorizedError) onUnauthorized();
      else setStatus(e ? OFFLINE : null);
    },
    [onUnauthorized],
  );
  const { decorations, load, move, save } = useDecorations(token, scene, report);
  const pet = pets.find((p) => p.id === selected);

  useEffect(() => {
    api
      .meadow(token)
      .then((res) => {
        setPets(res.pets);
        load(res.decorations);
        setLoaded(true);
        setStatus(null);
      })
      .catch(report);
  }, [token, load, report]);

  useEffect(() => {
    if (selected === null) return;
    let gone = false;
    setDiary(null);
    setStatus(null);
    api
      .meadowDiary(token, selected)
      .then((res) => !gone && setDiary(res.events))
      .catch((e) => {
        if (e instanceof UnauthorizedError) onUnauthorized();
        else if (!gone) setStatus(OFFLINE);
      });
    return () => {
      gone = true;
    };
  }, [token, selected, onUnauthorized]);

  const decorate = () =>
    api
      .treasures(token)
      .then((res) => {
        const found = new Set(res.items.map((t) => t.item));
        setOwned(TREASURES.map((t) => t.id).filter((id) => found.has(id)));
        setStatus(null);
        window.scrollTo(0, 0);
      })
      .catch(report);

  const decorating = owned !== null;
  const done = useCallback(() => {
    flushSync(() => {
      setOwned(null);
      setHeld(null);
    });
    decorateButton.current?.focus();
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || document.querySelector("dialog[open]")) return;
      if (decorating) done();
      else onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [decorating, done, onClose]);

  /** From the tray: into the grass if it isn't there yet, and ready to be moved. */
  const take = (item: TreasureId) => {
    flushSync(() => {
      if (!decorations.some((d) => d.item === item)) save(item, scene.freeSpot());
      setHeld(item);
    });
    const handle = document.getElementById(`placed-${item}`);
    handle?.focus({ preventScroll: true });
    handle?.scrollIntoView({ block: "nearest", inline: "nearest" });
  };

  const takeBack = (item: TreasureId) => {
    flushSync(() => {
      save(item, null);
      setHeld(null);
    });
    document.getElementById(`owned-${item}`)?.focus({ preventScroll: true });
  };

  const tap = (x: number, y: number) => {
    if (!decorating) {
      const found = scene.hit(x, y);
      if (found !== null) setSelected(found);
    } else if (held) save(held, scene.spotAt(x, y));
  };

  // The button that opened this is gone, so focus starts here.
  useEffect(() => page.current?.focus(), []);

  const cuddle = async (id: number) => {
    scene.cuddle(id);
    if (busy.current) return;
    busy.current = true;
    try {
      const { events } = await api.meadowCuddle(token, id);
      // Someone else may have been tapped meanwhile.
      if (scene.selected === id) setDiary(events);
      setStatus(null);
    } catch (e) {
      if (e instanceof UnauthorizedError) onUnauthorized();
      else setStatus(OFFLINE);
    } finally {
      busy.current = false;
    }
  };

  return (
    <main className="meadow" ref={page} tabIndex={-1}>
      <header>
        <h1>The Meadow</h1>
        <button type="button" className="link" onClick={onClose}>
          Back to {petName}
        </button>
      </header>
      <MeadowLcd scene={scene} selected={selected} onTap={tap}>
        {(cell) =>
          decorating &&
          decorations.map((d) => (
            <DecorationHandle
              key={d.item}
              scene={scene}
              decoration={d}
              cell={cell}
              held={held === d.item}
              onHold={() => setHeld(d.item)}
              onMove={(at) => move(d.item, at)}
              onDrop={(at) => save(d.item, at)}
              onTakeBack={() => takeBack(d.item)}
            />
          ))
        }
      </MeadowLcd>
      {decorating ? (
        <Tray
          owned={owned}
          placed={decorations.map((d) => d.item)}
          held={held}
          petName={petName}
          status={status}
          onTake={take}
          onTakeBack={takeBack}
          onDone={done}
        />
      ) : (
        loaded && (
          <button type="button" ref={decorateButton} className="chip decorate" onClick={decorate}>
            Decorate
          </button>
        )
      )}
      {status && !pet && !decorating && (
        <p className="caption" role="status">
          {status}
        </p>
      )}
      {!status && !decorating && pets.length === 0 && (
        <p className="caption">
          Nobody lives here yet. Two weeks after a hamster hatches, a new egg turns up. If you ever want to raise it, your
          grown-up hamster moves here and is happy forever.
        </p>
      )}
      {pet && (
        <Sheet labelledBy="resident" className="meadow-card" onClose={() => setSelected(null)}>
          <header>
            <h2 id="resident">{pet.name}</h2>
            <button type="button" className="link" onClick={() => setSelected(null)}>
              Close
            </button>
          </header>
          <p className="muted small">
            A {formOf(pet)} hamster{pet.fur && ` with ${pet.fur} fur`}, raised {DATES.formatRange(new Date(pet.hatchedAt), new Date(pet.movedAt))}
          </p>
          <p className="small">
            Moved here {Math.floor((Date.parse(pet.movedAt) - Date.parse(pet.hatchedAt)) / 86_400_000)} days old.
            {pet.favouriteFood && ` Favourite food: ${foodById(pet.favouriteFood).name}.`}
          </p>
          {pet.id === away ? (
            <p className="small">
              {pet.name} is out visiting {petName} and will be back soon.
            </p>
          ) : (
            <button type="button" className="btn wide" onClick={() => cuddle(pet.id)}>
              Cuddle {pet.name}
            </button>
          )}
          {status && (
            <p className="error" role="status">
              {status}
            </p>
          )}
          <div className="log">
            <h3>Diary</h3>
            {diary && <DiaryList events={diary} />}
          </div>
        </Sheet>
      )}
      {!decorating && pets.length > 0 && (
        <nav className="residents" aria-label="Who lives here">
          <p className="caption">Tap someone to say hello.</p>
          {pets.map((p) => (
            <button
              key={p.id}
              type="button"
              className="chip"
              onClick={() => setSelected(p.id)}
            >
              {p.name}
            </button>
          ))}
        </nav>
      )}
    </main>
  );
}

type TrayProps = {
  owned: TreasureId[];
  placed: TreasureId[];
  held: TreasureId | null;
  petName: string;
  status: string | null;
  onTake: (item: TreasureId) => void;
  onTakeBack: (item: TreasureId) => void;
  onDone: () => void;
};

/** The household's treasures, to put in the Meadow. */
function Tray({ owned, placed, held, petName, status, onTake, onTakeBack, onDone }: TrayProps) {
  const movable = held !== null && placed.includes(held);
  const first = useRef<HTMLElement>(null);
  // The button that opened this is gone, so focus goes along.
  useEffect(() => first.current?.focus({ preventScroll: true }), []);

  return (
    <section className="tray" aria-label="Decorate" ref={first} tabIndex={-1}>
      <header>
        <p role="status">
          {status ??
            (owned.length === 0
              ? `Your treasure box is still empty. ${petName} finds a little gift every day.`
              : movable
                ? "Drag it, or tap where it should go."
                : "Tap a treasure to put it in the grass.")}
        </p>
        {movable && (
          <button type="button" className="chip" onClick={() => onTakeBack(held)}>
            Take back
          </button>
        )}
        <button type="button" className="chip" onClick={onDone}>
          Done
        </button>
      </header>
      <p id="decorate-help" hidden>
        Arrow keys move it, Delete takes it back.
      </p>
      <ul>
        {TREASURES.filter((t) => owned.includes(t.id)).map((t) => (
          <li key={t.id}>
            <button
              type="button"
              id={`owned-${t.id}`}
              className={held === t.id ? "held" : undefined}
              aria-pressed={placed.includes(t.id)}
              aria-label={`${t.name}${placed.includes(t.id) ? ", in the Meadow" : ""}`}
              onClick={() => onTake(t.id)}
            >
              <PixelArt rows={t.rows} />
            </button>
          </li>
        ))}
      </ul>
    </section>
  );
}
