import { useEffect, useRef, useState, type FormEvent } from "react";
import { api, codeError, UnauthorizedError } from "../api";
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
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const card = useRef<HTMLFormElement>(null);
  useEffect(() => card.current!.focus({ preventScroll: true }), []);

  // Another link opened meanwhile takes this screen away, and then the answer no longer counts.
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
    };
  }, []);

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
      setError(e instanceof UnauthorizedError ? "This link doesn't work any more. Ask for a new one." : codeError(e));
      setBusy(false);
    }
  };

  return (
    <Welcome stage="egg" text="An egg is waiting just for you.">
      <form className="card" ref={card} tabIndex={-1} aria-labelledby="start-title" onSubmit={submit}>
        <h2 id="start-title">A hamster of your own</h2>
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
        <button type="button" className="btn secondary wide" disabled={busy} onClick={onCancel}>
          {loggedIn ? "Back to my Hammi" : "I have a household code"}
        </button>
      </form>
    </Welcome>
  );
}
