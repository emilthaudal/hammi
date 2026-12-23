import { useEffect, useMemo, useRef, useState } from "react";
import { api, UnauthorizedError } from "../api";
import { foodById } from "../game/foods";
import { formOf } from "../game/looks";
import { MeadowScene } from "../game/meadow";
import { DATES } from "../time";
import type { MeadowPet, PetEvent } from "../types";
import { DiaryList } from "./LogPanel";
import { MeadowLcd } from "./MeadowLcd";

type Props = { token: string; petName: string; onClose: () => void; onUnauthorized: () => void };

const OFFLINE = "Couldn't reach the Meadow. Try again in a moment.";

/** Where the household's former pets live. */
export function Meadow({ token, petName, onClose, onUnauthorized }: Props) {
  const [pets, setPets] = useState<MeadowPet[]>([]);
  const [status, setStatus] = useState<string | null>("Walking over…");
  const [selected, setSelected] = useState<number | null>(null);
  const [diary, setDiary] = useState<PetEvent[] | null>(null);
  const busy = useRef(false);
  const scene = useMemo(() => new MeadowScene(pets), [pets]);
  const pet = pets.find((p) => p.id === selected);

  useEffect(() => {
    api
      .meadow(token)
      .then((res) => {
        setPets(res.pets);
        setStatus(null);
      })
      .catch((e) => (e instanceof UnauthorizedError ? onUnauthorized() : setStatus(OFFLINE)));
  }, [token, onUnauthorized]);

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

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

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
    <main className="meadow">
      <header>
        <h1>The Meadow</h1>
        <button type="button" className="link" onClick={onClose}>
          Back to {petName}
        </button>
      </header>
      <MeadowLcd scene={scene} selected={selected} onTap={setSelected} />
      {status && (
        <p className="caption" role="status">
          {status}
        </p>
      )}
      {!status && pets.length === 0 && (
        <p className="caption">
          Nobody lives here yet. Two weeks after a hamster hatches, a new egg turns up. If you ever want to raise it, your
          grown-up hamster moves here and is happy forever.
        </p>
      )}
      {pet && (
        <section className="card meadow-card" aria-label={pet.name}>
          <h2>{pet.name}</h2>
          <p className="muted small">
            A {formOf(pet)} hamster{pet.fur && ` with ${pet.fur} fur`}, raised {DATES.formatRange(new Date(pet.hatchedAt), new Date(pet.movedAt))}
          </p>
          <p className="small">
            Moved here {Math.floor((Date.parse(pet.movedAt) - Date.parse(pet.hatchedAt)) / 86_400_000)} days old.
            {pet.favouriteFood && ` Favourite food: ${foodById(pet.favouriteFood).name}.`}
          </p>
          <button type="button" className="btn wide" onClick={() => cuddle(pet.id)}>
            Cuddle {pet.name}
          </button>
          <div className="log">
            <h3>Diary</h3>
            {diary && <DiaryList events={diary} />}
          </div>
        </section>
      )}
      {pets.length > 0 && (
        <nav className="residents" aria-label="Who lives here">
          {!pet && <p className="caption">Tap someone to say hello.</p>}
          {pets.map((p) => (
            <button
              key={p.id}
              type="button"
              className="chip"
              aria-pressed={p.id === selected}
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
