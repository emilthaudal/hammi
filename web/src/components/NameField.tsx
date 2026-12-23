import { useId, useState, type FormEvent } from "react";
import { refusal, UnauthorizedError } from "../api";

type Props = {
  label: string;
  value: string;
  maxLength: number;
  onSave: (name: string) => Promise<void>;
  onLogout: () => void;
};

export function NameField({ label, value, maxLength, onSave, onLogout }: Props) {
  const id = useId();
  const [name, setName] = useState(value);
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) return setMessage(`Pick a name of 1 to ${maxLength} characters.`);
    setSaving(true);
    try {
      await onSave(trimmed);
      setMessage("Saved!");
    } catch (err) {
      if (err instanceof UnauthorizedError) return onLogout();
      setMessage(refusal(err) ?? "Couldn't save the name. Try again.");
    } finally {
      setSaving(false);
    }
  };

  return (
    <form onSubmit={save} className="field">
      <label htmlFor={id}>{label}</label>
      <div className="row">
        <input
          id={id}
          value={name}
          maxLength={maxLength}
          autoComplete="off"
          onChange={(e) => {
            setName(e.target.value);
            setMessage(null);
          }}
        />
        <button type="submit" className="btn" disabled={saving || name.trim() === value}>
          Save
        </button>
      </div>
      {message && (
        <p className="muted small" role="status">
          {message}
        </p>
      )}
    </form>
  );
}
