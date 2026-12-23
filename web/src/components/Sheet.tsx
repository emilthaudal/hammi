import { useLayoutEffect, useRef, type ReactNode } from "react";

type Props = { labelledBy: string; className: string; onClose: () => void; children: ReactNode };

/** A card over the game. A modal <dialog>, so the browser keeps focus inside, closes it on Escape and gives focus back. */
export function Sheet({ labelledBy, className, onClose, children }: Props) {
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
      onClose={(e) => {
        if (!e.currentTarget.open) onClose();
      }}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <section className={`card ${className}`}>{children}</section>
    </dialog>
  );
}
