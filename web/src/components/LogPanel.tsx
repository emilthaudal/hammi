import { timeAgo } from "../time";
import type { PetEvent } from "../types";

type Props = { petName: string; events: PetEvent[]; onClose: () => void; onTreasures: () => void; onAlbum: () => void };

export function LogPanel({ petName, events, onClose, onTreasures, onAlbum }: Props) {
  return (
    <section className="card log" aria-label={`${petName}'s diary`}>
      <header>
        <h2>Diary</h2>
        <button type="button" className="link" onClick={onClose}>
          Close
        </button>
      </header>
      <div className="shelf">
        <button type="button" className="chip" onClick={onTreasures}>
          Treasure box
        </button>
        <button type="button" className="chip" onClick={onAlbum}>
          Album
        </button>
      </div>
      <DiaryList events={events} />
    </section>
  );
}

/** Diary lines, newest first. */
export function DiaryList({ events }: { events: PetEvent[] }) {
  if (events.length === 0) return <p className="muted">Nothing has happened yet.</p>;
  return (
    <ul>
      {events.map((e, i) => (
        <li key={`${e.at}-${i}`}>
          <span>{e.text}</span>
          <time dateTime={e.at} className="muted">
            {timeAgo(e.at)}
          </time>
        </li>
      ))}
    </ul>
  );
}
