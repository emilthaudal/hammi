// Asks for the pet while the app itself is still downloading. src/api.ts takes the answer. Not async: it has to run before
// the app does, or a later poll would get this old answer.
try {
  const token = localStorage.getItem("hammi.token");
  if (token) {
    const state = fetch("/api/state", { headers: { Authorization: `Bearer ${token}` } });
    state.catch(() => undefined);
    window.early = { token, state };
  }
} catch {
  // Blocked storage: nobody is logged in.
}
