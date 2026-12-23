import { useEffect, useState } from "react";
import { api, codeError, UnauthorizedError } from "../api";
import type { Session } from "../storage";
import type { Household, Invited } from "../types";
import { Sheet } from "./Sheet";

type Props = { session: Session; invite: string | null; onStay: () => void; onSwitch: () => void; onLogout: () => void };

/** Asks before a link moves someone who is logged in to another household, or without `invite` to one of their own. */
export function SwitchHousehold({ session, invite, onStay, onSwitch, onLogout }: Props) {
  const [homes, setHomes] = useState<{ current: Household; invited: Invited | null } | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let gone = false;
    (async () => {
      try {
        const current = await api.household(session.token).catch((e) => {
          if (e instanceof UnauthorizedError) onLogout();
          throw e;
        });
        const invited = invite === null ? null : await api.code(invite);
        if (gone) return;
        if (current.code === invited?.code) onStay();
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
    <Sheet labelledBy="switch-title" className="dialog" onClose={onStay}>
        <h2 id="switch-title">
          {!homes ? "This link didn't open" : homes.invited ? `Move to ${homes.invited.name}?` : "Start a household of your own?"}
        </h2>
        {homes ? (
          <>
            <p>
              You're looking after a hamster at {homes.current.name} now. This device can be in one household at a time.
            </p>
            <p>
              Nothing is lost if you {homes.invited ? "move" : "start your own"}. To come back, use the code <span className="code">{homes.current.code}</span>
            </p>
            <button type="button" className="btn wide" onClick={onSwitch}>
              {homes.invited ? "Move" : "Start my own"}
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
    </Sheet>
  );
}
