import { useEffect, useState } from "react";
import { api, codeError, UnauthorizedError } from "../api";
import type { Session } from "../storage";
import type { Household } from "../types";

type Props = { session: Session; invite: string; onStay: () => void; onSwitch: () => void; onLogout: () => void };

/** Asks before an invite link moves someone who is logged in to another household. */
export function SwitchHousehold({ session, invite, onStay, onSwitch, onLogout }: Props) {
  const [homes, setHomes] = useState<{ current: Household; invited: Household } | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let gone = false;
    (async () => {
      try {
        const current = await api.household(session.token).catch((e) => {
          if (e instanceof UnauthorizedError) onLogout();
          throw e;
        });
        const invited = await api.code(invite);
        if (gone) return;
        if (current.code === invited.code) onStay();
        else setHomes({ current, invited });
      } catch (e) {
        if (!gone) setError(codeError(e));
      }
    })();
    return () => {
      gone = true;
    };
  }, [session.token, invite, onStay, onLogout]);

  if (!homes && !error) return null;
  return (
    <div className="overlay" role="dialog" aria-modal="true" aria-labelledby="switch-title">
      <section className="card dialog">
        <h2 id="switch-title">{homes ? `Move to ${homes.invited.name}?` : "This invite didn't open"}</h2>
        {homes ? (
          <>
            <p>
              You're looking after a hamster at {homes.current.name} now. This device can be in one household at a time.
            </p>
            <p>
              Nothing is lost if you move. To come back, use the code <span className="code">{homes.current.code}</span>
            </p>
            <button type="button" className="btn wide" onClick={onSwitch}>
              Move
            </button>
            <button type="button" className="btn secondary wide" onClick={onStay}>
              Stay
            </button>
          </>
        ) : (
          <>
            <p>{error}</p>
            <button type="button" className="btn wide" onClick={onStay}>
              OK
            </button>
          </>
        )}
      </section>
    </div>
  );
}
