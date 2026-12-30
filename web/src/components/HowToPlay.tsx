import { GAMES } from "../game/games/common";
import { PixelIcon, type IconId } from "./Icons";

const iconHelp = (petName: string): [IconId, string, string][] => [
  ["meal", "Meal", `Pick a proper meal when ${petName}'s tummy rumbles.`],
  ["snack", "Snack", `A little treat for fun. ${petName} has a secret favourite!`],
  ["play", "Play", "Choose one of three mini-games."],
  ["clean", "Clean", "Tidy away the little droppings."],
  ["lights", "Lights", `Turn the lights off so a sleeping ${petName} rests even better.`],
  ["pet", "Cuddle", `Give ${petName} a cuddle.`],
  ["stats", "Stats", `See food, fun and rest as hearts, plus ${petName}'s age.`],
  ["log", "Diary", `What everyone did with ${petName}, the treasure box and the album.`],
];

/** A short, friendly guide, folded into small sections so it reads well on a phone. */
export function HowToPlay({ petName }: { petName: string }) {
  return (
    <div className="field how-to">
      <label>How to play</label>

      <details>
        <summary>The buttons</summary>
        <p>Tap any icon around the screen to use it straight away.</p>
        <p>
          Or use the buttons like the real toy: <strong>A</strong> moves the highlight, <strong>B</strong> chooses,{" "}
          <strong>C</strong> goes back or cancels.
        </p>
        <p>Tap the screen itself to give {petName} a cuddle.</p>
        <p>
          If {petName} is asleep, a tap wakes it up for a sleepy snack or a game. Leave it be and it dozes off again: after
          10 minutes, or 5 with the lights off.
        </p>
      </details>

      <details>
        <summary>The icons</summary>
        <ul className="icon-help">
          {iconHelp(petName).map(([id, label, text]) => (
            <li key={id}>
              <PixelIcon id={id} />
              <span>
                <strong>{label}</strong> {text}
              </span>
            </li>
          ))}
        </ul>
      </details>

      <details>
        <summary>Little signs from {petName}</summary>
        <p>
          Tiny badges in the corner of the screen blink when {petName} is <strong>hungry</strong> (a bowl),{" "}
          <strong>bored</strong> (a wheel) or <strong>tired</strong> (a low battery).
        </p>
        <p>A pink dot on Meal, Play or Clean shows what would help most. Droppings mean it's time to clean.</p>
        <p>
          Nothing bad happens if you're busy. If nobody has time for a day or so, <strong>Granny Hazel</strong> comes to stay. {petName} is
          in good paws then: it needs nothing, doesn't grow older without you, and sends no notifications. She goes home when you tap{" "}
          <strong>I'm back</strong> or do anything with {petName}.
        </p>
        <p>
          Want a break now? Ask her to come in <strong>Settings</strong>.
        </p>
      </details>

      <details>
        <summary>Wishes and gifts</summary>
        <p>
          Sometimes {petName} daydreams about something in a <strong>thought bubble</strong>, and its icon glows. Grant the
          wish for an extra happy {petName}.
        </p>
        <p>
          Every day {petName} finds a <strong>little gift</strong> for each of you. Tap the present on the screen to open
          it, and collect them all in the treasure box.
        </p>
        <p>
          Once someone lives in the Meadow, or you have friends, a pet may <strong>drop by</strong> for an hour or two, about once a
          week, and leave a present for all of you. It waits until one of you opens it.
        </p>
        <p>
          While someone is visiting, tap <strong>Hug</strong> below the screen and {petName} gives them a big one. It makes them both
          happier.
        </p>
      </details>

      <details>
        <summary>New eggs and the Meadow</summary>
        <p>
          Two weeks after {petName} hatched, a <strong>new egg</strong> turns up. It waits as long as you like, and you never
          have to take it.
        </p>
        <p>
          If you do want to raise it, tap the egg. {petName} can <strong>stay at home</strong> as its big sibling: all grown up,
          always happy, and with nothing to look after. The buttons are for the little one. Tap <strong>Hug</strong> and the two
          have a cuddle.
        </p>
        <p>
          A grown-up hamster can also live in <strong>the Meadow</strong>. Tap the flower in the top corner to visit, give out
          cuddles and read old diaries. Whoever is there can <strong>come home</strong> whenever you like, and go out again. There's
          room for one big sibling at home at a time.
        </p>
        <p>
          Tap <strong>Decorate</strong> there to put your treasures in the grass. Drag them where you like, or take them back. They
          stay in your treasure box too.
        </p>
        <p>
          A new hamster sometimes <strong>takes after</strong> one of the grown-ups: a favourite food, a patch of colour or a funny
          little habit.
        </p>
      </details>

      <details>
        <summary>Forms, colours and the album</summary>
        <p>
          You never know which <strong>fur colour</strong> is in an egg until it hatches, and some are rare. When a hamster is four days old it grows
          up into one of several <strong>forms</strong>. Which one depends on how you look after it, and they are all good. A few
          are secret.
        </p>
        <p>
          The <strong>album</strong>, in the diary, remembers everyone you've raised. The ones you haven't met yet leave a little
          hint.
        </p>
      </details>

      <details>
        <summary>Family and friends</summary>
        <p>
          In Settings you can <strong>invite someone</strong> to look after {petName} with you, or give them{" "}
          <strong>a hamster of their own</strong>: a new egg in their own household.
        </p>
        <p>
          Share a <strong>friend link</strong> from there with another household, and your pets visit each other now and then. All you
          see of each other is the pet's name and looks, and what the household is called.
        </p>
      </details>

      <details>
        <summary>The games</summary>
        <ul className="game-help">
          {GAMES.map((g) => (
            <li key={g.id}>
              <strong>{g.title}.</strong> {g.howTo(petName)}
            </li>
          ))}
        </ul>
        <p>Each game scores up to five hearts, and every game cheers {petName} up.</p>
      </details>
    </div>
  );
}
