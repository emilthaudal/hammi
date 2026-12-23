export type Session = { token: string; name: string };

const TOKEN_KEY = "hammi.token";
const NAME_KEY = "hammi.name";

export function loadSession(): Session | null {
  try {
    const token = localStorage.getItem(TOKEN_KEY);
    const name = localStorage.getItem(NAME_KEY);
    return token && name ? { token, name } : null;
  } catch {
    return null;
  }
}

export function saveSession(session: Session) {
  try {
    localStorage.setItem(TOKEN_KEY, session.token);
    localStorage.setItem(NAME_KEY, session.name);
  } catch {
    // Private mode or blocked storage: the session lasts until the tab closes.
  }
}

const FIRST_KEY = "hammi.first";

/** Whether this device has already looked if the pet is the first of its form. */
export function sawFirst(pet: number): boolean {
  try {
    return localStorage.getItem(FIRST_KEY) === String(pet);
  } catch {
    return true;
  }
}

export function setSawFirst(pet: number) {
  try {
    localStorage.setItem(FIRST_KEY, String(pet));
  } catch {
    // Not kept, and `sawFirst` says yes then.
  }
}

export function clearSession() {
  try {
    localStorage.removeItem(TOKEN_KEY);
    localStorage.removeItem(NAME_KEY);
  } catch {
    // Nothing stored, nothing to clear.
  }
}
