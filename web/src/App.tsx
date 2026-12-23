import { useCallback, useEffect, useState } from "react";
import { GameScreen } from "./components/GameScreen";
import { Login } from "./components/Login";
import { Start } from "./components/Start";
import { SwitchHousehold } from "./components/SwitchHousehold";
import { movePush } from "./push";
import { clearSession, loadSession, saveSession, type Session } from "./storage";

type Link = { kind: "join" | "start"; secret: string };

/** An invite link, /#join=<code>, or a start link, /#start=<key>. Takes it out of the address bar. */
function takeLink(): Link | null {
  const [, kind, secret] = location.hash.match(/^#(join|start)=(.+)$/) ?? [];
  if (!secret) return null;
  history.replaceState(null, "", location.pathname + location.search);
  const link = { kind: kind as Link["kind"], secret };
  try {
    return { ...link, secret: decodeURIComponent(secret) };
  } catch {
    return link;
  }
}

const openedWith = takeLink();

export function App() {
  const [session, setSession] = useState<Session | null>(loadSession);
  const [link, setLink] = useState(openedWith);
  const [switching, setSwitching] = useState(false);
  const [justStarted, setJustStarted] = useState(false);

  // A link opened while the app is already open.
  useEffect(() => {
    const onHashChange = () => {
      const link = takeLink();
      if (!link) return;
      setLink(link);
      setSwitching(false);
    };
    window.addEventListener("hashchange", onHashChange);
    return () => window.removeEventListener("hashchange", onHashChange);
  }, []);

  const dropLink = useCallback(() => {
    setLink(null);
    setSwitching(false);
  }, []);

  const login = useCallback(
    (s: Session, started = false) => {
      saveSession(s);
      setSession(s);
      setJustStarted(started);
      dropLink();
    },
    [dropLink],
  );

  // After logging in, and again each time the app opens in case it failed. Settings shows it when it keeps failing.
  useEffect(() => {
    if (session) movePush(session.token).catch(() => undefined);
  }, [session]);

  const logout = useCallback(() => {
    clearSession();
    setSession(null);
  }, []);

  const invite = link?.kind === "join" ? link.secret : null;
  if (!session || switching) {
    if (link?.kind === "start")
      return (
        <Start
          key={link.secret}
          startKey={link.secret}
          loggedIn={session !== null}
          onStart={(s) => login(s, true)}
          onCancel={dropLink}
        />
      );
    return <Login key={invite} invite={invite} onLogin={login} onCancel={session ? dropLink : undefined} />;
  }
  return (
    <>
      <GameScreen key={session.token} session={session} justStarted={justStarted} onLogout={logout} />
      {link && (
        <SwitchHousehold
          key={link.secret}
          session={session}
          invite={invite}
          onStay={dropLink}
          onSwitch={() => setSwitching(true)}
          onLogout={logout}
        />
      )}
    </>
  );
}
