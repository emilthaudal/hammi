import { useEffect, useRef, useState, type FormEvent } from "react";
import { api, refusal, startError, UnauthorizedError } from "../api";
import type { Session } from "../storage";
import { Welcome } from "./Welcome";

const newToken = () => Array.from(crypto.getRandomValues(new Uint8Array(32)), (b) => b.toString(16).padStart(2, "0")).join("");

type Props = {
  /** The key from a start link. */
  startKey: string;
  loggedIn: boolean;
  onStart: (s: Session) => void;
  onCancel: () => void;
};

/** Starts a household of one's own, with a new egg. */
export function Start({ startKey, loggedIn, onStart, onCancel }: Props) {
  // Kept for every try, so that trying again after a lost answer can't make a second household.
  const [token] = useState(newToken);
  /** Why this link can't start anything now, so there is nothing to fill in. */
  const [closed, setClosed] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const card = useRef<HTMLFormElement>(null);
  // Another link opened meanwhile takes this screen away, and then the answer no longer counts.
  const gone = useRef(false);
  useEffect(() => {
    card.current!.focus({ preventScroll: true });
    gone.current = false;
    return () => {
      gone.current = true;
    };
  }, []);

  useEffect(() => {
    api.checkStart(startKey).catch((e) => {
      // Any other problem may be over by the time the names are filled in.
      if (e instanceof UnauthorizedError || refusal(e)) setClosed(startError(e));
    });
  }, [startKey]);

  const submit = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget);
    const [household, name, egg] = ["household", "name", "egg"].map((field) => String(form.get(field)).trim());
    if (!household || !name || !egg) return setError("Fill in all three names first.");
    setBusy(true);
    setError(null);
    try {
      const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
      const session = await api.start({ key: startKey, token, household, name, egg, tz });
      if (!gone.current) onStart(session);
    } catch (e) {
      setError(startError(e));
      setBusy(false);
    }
  };

  return (
    <Welcome stage="egg" text={closed ? "A little hamster to look after together." : "An egg is waiting just for you."}>
      <form className="card" ref={card} tabIndex={-1} aria-labelledby="start-title" onSubmit={submit}>
        <h2 id="start-title">{closed ? "This link didn't open" : "A hamster of your own"}</h2>
        {closed ? (
          <p className="muted small" role="alert">
            {closed}
          </p>
        ) : (
          <>
            <p className="muted small">It hatches about five minutes after you start. You can invite others to help look after it.</p>
            <div className="field">
              <label htmlFor="start-household">Name for your household</label>
              <input id="start-household" name="household" autoComplete="off" maxLength={32} />
            </div>
            <div className="field">
              <label htmlFor="start-name">Your name</label>
              <input id="start-name" name="name" autoComplete="given-name" maxLength={24} />
            </div>
            <div className="field">
              <label htmlFor="start-egg">Name for your hamster</label>
              <input id="start-egg" name="egg" autoComplete="off" maxLength={16} />
            </div>
            {error && (
              <p className="error" role="alert">
                {error}
              </p>
            )}
            <button type="submit" className="btn wide" disabled={busy}>
              {busy ? "Fetching your egg…" : "Say hi to the egg"}
            </button>
          </>
        )}
        <button type="button" className="btn secondary wide" onClick={onCancel}>
          {loggedIn ? "Back to my Hammi" : "I have a household code"}
        </button>
      </form>
    </Welcome>
  );
}
