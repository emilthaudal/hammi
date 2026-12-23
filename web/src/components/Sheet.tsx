import { useLayoutEffect, useRef, type ReactNode } from "react";

type Props = {
  labelledBy: string;
  className: string;
  /** Something is under way that can't be taken back, so it can't be closed. */
  locked?: boolean;
  onClose: () => void;
  children: ReactNode;
};

/** A card over the game. A modal <dialog>, so the browser keeps focus inside, closes it on Escape and gives focus back. */
export function Sheet({ labelledBy, className, locked, onClose, children }: Props) {
  const ref = useRef<HTMLDialogElement>(null);

  // A layout effect, because focus can only go back while the dialog is still in the page.
  useLayoutEffect(() => {
    const dialog = ref.current!;
    dialog.showModal();
    // The sheet itself rather than its first button, so a stray Space or Enter presses nothing.
    dialog.focus();
    return () => dialog.close();
  }, []);

  return (
    <dialog
      ref={ref}
      className="overlay"
      tabIndex={-1}
      aria-labelledby={labelledBy}
      onCancel={(e) => {
        if (locked && e.target === e.currentTarget) e.preventDefault();
      }}
      onClose={(e) => {
        if (e.currentTarget.open) return;
        // Browsers let a second Escape through.
        if (locked) e.currentTarget.showModal();
        else onClose();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget && !locked) onClose();
      }}
    >
      <section className={`card ${className}`}>{children}</section>
    </dialog>
  );
}
