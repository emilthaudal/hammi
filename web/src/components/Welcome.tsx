import { useMemo, type ReactNode } from "react";
import { Scene } from "../game/scene";
import type { PetView } from "../types";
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
  housemate: null,
  presentFrom: null,
  sitter: null,
};

/** The little screen and the name, above the card for logging in or starting a household. */
export function Welcome({ stage, text, children }: { stage: "baby" | "egg"; text: string; children: ReactNode }) {
  const scene = useMemo(() => {
    const s = new Scene();
    s.setPet({ ...DEMO, stage });
    return s;
  }, [stage]);

  return (
    <main className="login">
      <div className="login-screen">
        <Lcd scene={scene} />
      </div>
      <h1>Hammi</h1>
      <p className="muted">{text}</p>
      {children}
    </main>
  );
}
