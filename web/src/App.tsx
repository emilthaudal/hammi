import { useCallback, useEffect, useState } from "react";
import { GameScreen } from "./components/GameScreen";
import { Login } from "./components/Login";
import { SwitchHousehold } from "./components/SwitchHousehold";
import { movePush } from "./push";
import { clearSession, loadSession, saveSession, type Session } from "./storage";

/** The code from an invite link, /#join=<code>. Takes it out of the address bar. */
function takeInvite(): string | null {
  const code = location.hash.match(/^#join=(.+)$/)?.[1];
  if (!code) return null;
  history.replaceState(null, "", location.pathname + location.search);
  try {
    return decodeURIComponent(code);
  } catch {
    return code;
  }
}

const openedWith = takeInvite();

export function App() {
  const [session, setSession] = useState<Session | null>(loadSession);
  const [invite, setInvite] = useState(openedWith);
  const [switching, setSwitching] = useState(false);

  // An invite link opened while the app is already open.
  useEffect(() => {
    const onHashChange = () => {
      const code = takeInvite();
      if (!code) return;
      setInvite(code);
      setSwitching(false);
    };
    window.addEventListener("hashchange", onHashChange);
    return () => window.removeEventListener("hashchange", onHashChange);
  }, []);

  const dropInvite = useCallback(() => {
    setInvite(null);
    setSwitching(false);
  }, []);

  const login = useCallback(
    (s: Session) => {
      saveSession(s);
      setSession(s);
      dropInvite();
    },
    [dropInvite],
  );

  // After logging in, and again each time the app opens in case it failed. Settings shows it when it keeps failing.
  useEffect(() => {
    if (session) movePush(session.token).catch(() => undefined);
  }, [session]);

  const logout = useCallback(() => {
    clearSession();
    setSession(null);
  }, []);

  if (!session || switching)
    return <Login key={invite} invite={invite} onLogin={login} onCancel={session ? dropInvite : undefined} />;
  return (
    <>
      <GameScreen key={session.token} session={session} onLogout={logout} />
      {invite && (
        <SwitchHousehold
          key={invite}
          session={session}
          invite={invite}
          onStay={dropInvite}
          onSwitch={() => setSwitching(true)}
          onLogout={logout}
        />
      )}
    </>
  );
}
