import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { api, codeError } from "../api";
import { Scene } from "../game/scene";
import type { Session } from "../storage";
import type { Household, PetView } from "../types";
import { Lcd } from "./Lcd";

const DEMO: PetView = {
  id: 0,
  name: "Hammi",
  stage: "baby",
  form: null,
  secretForm: null,
  fur: null,
  patch: null,
  habit: null,
  hatchesAt: null,
  ageDays: 0,
  fullness: 100,
  fun: 100,
  energy: 100,
  poops: 0,
  asleep: false,
  groggy: false,
  lightsOff: false,
  mood: "happy",
  serverTime: new Date().toISOString(),
  events: [],
  wish: null,
  celebration: null,
  giftAvailable: false,
  favouriteFood: null,
  eggOffered: false,
  visitor: null,
  presentFrom: null,
};

type Props = {
  /** The code from an invite link. */
  invite: string | null;
  onLogin: (s: Session) => void;
  /** Set when already logged in to another household. */
  onCancel?: () => void;
};

export function Login({ invite, onLogin, onCancel }: Props) {
  const scene = useMemo(() => {
    const s = new Scene();
    s.setPet(DEMO);
    return s;
  }, []);
  const [code, setCode] = useState(invite ?? "");
  const [home, setHome] = useState<(Household & { members: string[] }) | null>(null);
  const [adding, setAdding] = useState(false);
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(invite !== null);

  const open = useCallback(async (code: string) => {
    setBusy(true);
    setError(null);
    try {
      const found = await api.code(code);
      setHome(found);
      setAdding(found.members.length === 0);
    } catch (e) {
      setError(codeError(e));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    if (invite) open(invite);
  }, [invite, open]);

  // Take keyboards and screen readers along to the names. With none to pick, the name field takes focus itself.
  const picker = useRef<HTMLElement>(null);
  useEffect(() => {
    if (home && home.members.length > 0) picker.current!.focus();
  }, [home]);

  // Leaving while a login is on its way means its answer no longer counts.
  const attempt = useRef(0);
  const abandon = () => {
    attempt.current++;
  };
  useEffect(() => abandon, []);

  const enter = async (name: string) => {
    if (!home) return;
    const mine = ++attempt.current;
    setBusy(true);
    setError(null);
    try {
      const session = await api.login(home.code, name);
      if (attempt.current === mine) onLogin(session);
    } catch (e) {
      if (attempt.current !== mine) return;
      setError(codeError(e));
      setBusy(false);
    }
  };

  const submitCode = (e: FormEvent) => {
    e.preventDefault();
    if (!code.trim()) return setError("Type your household's code first.");
    open(code);
  };

  const submitName = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError("Type your name first.");
    enter(name);
  };

  const back = () => {
    if (onCancel) return onCancel();
    abandon();
    setBusy(false);
    setHome(null);
    setError(null);
  };

  return (
    <main className="login">
      <div className="login-screen">
        <Lcd scene={scene} />
      </div>
      <h1>Hammi</h1>
      <p className="muted">A little hamster to look after together.</p>
      {!home ? (
        <form className="card" onSubmit={submitCode}>
          <div className="field">
            <label htmlFor="code">Household code</label>
            <input
              id="code"
              className="code"
              autoFocus={code !== ""}
              autoComplete="off"
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              value={code}
              onChange={(e) => setCode(e.target.value)}
            />
            <p className="muted small">Anyone who already looks after Hammi can find it in Settings.</p>
          </div>
          {error && (
            <p className="error" role="alert">
              {error}
            </p>
          )}
          <button type="submit" className="btn wide" disabled={busy}>
            {busy ? "Opening…" : "Continue"}
          </button>
          {onCancel && (
            <button type="button" className="btn secondary wide" onClick={onCancel}>
              Back to my Hammi
            </button>
          )}
        </form>
      ) : (
        <section className="card" ref={picker} tabIndex={-1} role="group" aria-labelledby="household who">
          <header>
            <h2 id="household">{home.name}</h2>
            <button type="button" className="link" onClick={back}>
              {onCancel ? "Cancel" : "Other code"}
            </button>
          </header>
          {home.members.length > 0 && (
            <>
              <p id="who" className="muted small">
                Who are you?
              </p>
              <ul className="people">
                {home.members.map((member) => (
                  <li key={member}>
                    <button type="button" disabled={busy} onClick={() => enter(member)}>
                      {member}
                    </button>
                  </li>
                ))}
              </ul>
            </>
          )}
          {adding ? (
            <form className="field" onSubmit={submitName}>
              <label htmlFor="your-name">Your name</label>
              <div className="row">
                <input
                  id="your-name"
                  autoComplete="given-name"
                  autoFocus
                  maxLength={24}
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                />
                <button type="submit" className="btn" disabled={busy}>
                  Say hi
                </button>
              </div>
            </form>
          ) : (
            <button type="button" className="btn secondary wide" disabled={busy} onClick={() => setAdding(true)}>
              I'm someone new
            </button>
          )}
          {error && (
            <p className="error" role="alert">
              {error}
            </p>
          )}
        </section>
      )}
    </main>
  );
}
