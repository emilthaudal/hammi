# Hammi design

Hammi is a pet hamster inspired by the physical Tamagotchi, built as an installable web app (PWA). Each household looks after one pet at a time: everyone who signs in with the household's code shares it, on any device. A grown-up pet stays home as its big sibling when a new egg comes, or lives in the Meadow.

The game is gentle. Neglect only makes Hammi sad, and after a day or so a sitter takes over; it never dies, gets sick or runs away, and a sad Hammi cheers up as soon as someone cares for it again. Every adult form is a good outcome.

## Architecture

```
web/     Vite + React + TypeScript PWA (static build)
server/  Rust (axum + Postgres) — owns the game, serves the API and web/dist
```

The server is authoritative. It ticks every household's pet once a minute whether or not anyone has the app open, and sends Web Push notifications. The client renders state, sends actions, and runs the mini-game locally (it reports only the result).

Postgres is the source of truth; the server keeps no pet in memory. Every action and every tick is one transaction that locks the household's pet row, brings the pet up to now, applies the change and saves it, so two servers can briefly run side by side during a deploy. What to push is decided and saved in that transaction and sent after it commits: a push can be lost in a crash, but is never sent twice.

**Looking saves nothing.** Every open app asks for the state every 5 seconds. What the pet needs follows from the saved pet and the time, so `GET /api/state` reads the pet without locking it, brings it up to now in memory and answers. It decides nothing that is up to chance, and what it shows was saved, or follows from that and the time. When something has happened since the last save (it hatched, grew, fell asleep, woke up, made a dropping, had a birthday, or has something to pick up from a visit), the look takes the same path as an action instead: it locks the pet, saves what happened and shows that. So hatching is seen at once, and written down once, whoever looks.

The ticker saves every pet once a minute. When nothing but time has passed and there is nothing to push, it doesn't wait for the disk (`synchronous_commit = off`): a crash of Postgres can lose that save, and the next tick then works out the same again. Everything else is on disk before the answer or the push goes out.

The app ignores the answer to a look when an action was answered while it was under way, because it may be from before that action.

The server closes a database connection that has been idle for 30 seconds. A network can drop connections without closing them, and the ticker would otherwise try the dead ones one a minute while no pet moves on.

Requests of one household also take turns inside the server, before they take a database connection. Otherwise a flood from one household would hold all 10 connections while it waits for its own pet, and everyone else would wait with it. At most 32 requests of a household can be under way, and one waits at most 10 seconds for its turn; after that the answer is a friendly 429. Each takes a few milliseconds, so a family doesn't come near that. The ticker doesn't take turns: it waits for the pet's row only. A request that concerns two households, such as a yes to a friend link, takes only the turn of the household that sends it, so no two requests can wait for each other's turns.

Deployed as one Railway service from the root `Dockerfile`, plus a Postgres database.

### Data

The schema is in `server/migrations` and is applied at startup. A **household** has a name, a `code`, a `start_key`, a time zone and special days. **Members** are the names people signed in with; a name that differs only in capitals or surrounding spaces is the same member. ("Emil" and "emil" from the SQLite days are still two: the exact spelling wins.) **Sessions** store only the sha256 of the token. A household has one active **pet**: the simulation state is JSON, and its **events** (the diary) are trimmed to the newest 200. Pets with `moved_to_meadow_at` set are all grown up and live in the Meadow, or at home when `housemate_since` is set too (see New eggs and the Meadow); partial unique indexes allow only one pet without the first, and one with the second, per household. **Gifts** belong to a member; **treasures**, **decorations** and **push subscriptions** to the household. Every query is limited to the caller's household.

### First start

When there are no households yet, the server creates one from `HAMMI_PASSCODE`, `HAMMI_TZ` and `HAMMI_CELEBRATE` before it starts listening. These three are not read after that.

If `LEGACY_SQLITE_PATH` (or `DATABASE_PATH`) is set, the pet and everything around it is imported from that SQLite database, in one transaction, from a copy so the original is never written to. A missing or damaged file, or one without a pet, stops the server and leaves Postgres empty. Only with no path set does the household start with a new egg.

## Signing in

A household has a **code** and an **invite link**, no email or passwords. Whoever has the code can see the members' names, sign in as any of them or add a new one. Signing in gives a long-lived token; the name appears in the diary.

- **Codes** are 8 random characters shown as `XXXX-XXXX`, without the look-alikes 0/O and 1/I/L. Capitals, dashes and spaces don't matter when typing one. The first household keeps `HAMMI_PASSCODE` as its code, which has to match exactly.
- **Invite link:** `https://<host>/#join=<code>`. The fragment never reaches the server or its logs, and the app removes it from the address bar. Someone who is already in another household is asked before moving, and a device that gets notifications then gets them from the new household. The app tells the server again each time it opens, and Settings says so when that fails.
- **Settings** shows the code, shares the link and lets any member rename the household. On iPhone the Home Screen app may not share Safari's login, so Settings says it may ask for the code once.

**Wrong codes** are limited in memory, per 10 minutes: 10 from one address (an IPv6 /48 counts as one) and 300 from everyone together. After that the answer is 429, also for a right code. Right codes don't count, and everyone who is signed in is unaffected. An address where a member of a household has used the app since the server started gets 60 instead, whatever the others do, so neither an attack from elsewhere nor a guessing neighbour easily locks a family out at home. Someone new, somewhere new, may have to wait it out. Households that came from a start link don't give their address this, because anyone can start one. Every wrong code gets the same answer from the same single query.

The address is `X-Real-IP` and nothing else. Railway's edge overwrites it on every request, and takes it from `CF-Connecting-IP` only when Cloudflare's own (IPv4) addresses connect. `CF-Connecting-IP` itself reaches the server unchecked, so anyone who goes around Cloudflare can forge it. If `X-Real-IP` ever were forgeable, the shared limit still holds. An `X-Real-IP` inside [Cloudflare's own ranges](https://www.cloudflare.com/ips) can be any number of visitors, so only the shared limit applies to it.

### Starting a household

Anyone can give someone else a hamster of their own. Next to the invite, Settings shares a **start link**, `https://<host>/#start=<key>`. The invite is for looking after this pet together; the start link is for a new household with a new egg.

- **The key** is a random secret of its own (122 bits), one per household and never its code. It opens nothing in the household it came from, and no answer says whose it is. Only members get to see it. A new household has its own, so it can be passed on. Like a code, it leaves the address bar at once and is never logged.
- **The screen** asks for the household's name, the visitor's name and the egg's name, and goes straight to the game. The egg counts as found, so it hatches after 5 minutes. A line below the device says that the code and invite link are in Settings, until Settings has been opened. The time zone is the browser's; none, or one the server doesn't know, becomes `Europe/Copenhagen`. Going back works while the answer is still under way, and the answer then no longer logs in.
- **A link that was replaced or used up** says so when it is opened, instead of the form. A wrong key counts as a wrong code there too.
- **Someone already logged in** is asked first, with the code to come back, as with an invite. Until the new household is made, cancelling changes nothing.
- **One transaction** makes the household, egg, member, login and diary line. The app picks the login token itself and sends the same one on every try, so a double tap, or a retry after a lost answer, gets the household that was already made.
- **Limits:** 10 new households in 24 hours with one key and 30 with all keys together, counted in the database (`started_with` is the key that was used). After that the answer is a friendly 429. Those from `new-household` don't count. Wrong keys count as wrong codes, see above. The server makes one household at a time; whoever has waited 2 seconds for a turn gets a friendly 429, so a flood doesn't take the database connections from everyone else.
- **Stopping a leaked link:** `new-code` replaces the key together with the code. Households already started with it stay, and so do their own links.

### Friends

Two households can be friends. All it does is let their pets visit each other, see Visitors. Nobody is told by push about any of this, and there is nothing to compare, score or answer in time.

- **The friend link**, `https://<host>/#friend=<key>`, is shared from Settings. The key is a random secret of its own (`friend_key`), never the code or the start key. Sharing it is the household's yes, so whoever opens it is asked "Be friends with …?", and a yes makes it mutual at once. Someone who isn't logged in is told that they need a hamster first; the key waits on the device until they have answered. Your own link, and that of someone who is a friend already, says so. A wrong key counts as a wrong code, but is a 404, because the app takes a 401 for being logged out.
- **After a start link** the new household can ask whoever gave them the egg (`friend_offer`). That needs a yes from both, because sharing an egg is not a yes to being friends. Both questions are one quiet line below the device that can be left alone for ever. The new household's question doesn't name the other, because a start link doesn't say whose it is. It can be answered once, and nobody hears of a no.
- **What friends see:** the pet's name and looks, and the household's name, in the list of friends and during a visit. Never the code or keys, the diary, who lives there, the pet's stats or mood, or when anyone plays. The API returns nothing else either, not even ids: a friend is known by the friendship's random id. The test `friends_see_only_a_name_a_look_and_a_household` lists every field.
- **Names from another household** are cleaned up before they are shown or written in a diary: no invisible characters or ones that turn the text around, and at most two accents on a letter.
- **Ending it** takes a confirm, works from either side and tells the other nothing. There are no more visits; one that is going on ends as usual, and presents and diary lines stay. The household's friend key is replaced, so an old link doesn't undo it.
- **Limits:** 20 friends, and 10 households waiting for an answer. `new-code` replaces the friend key too; friends stay.

`friendships` has one row for a pair, with the lower household id first; `waiting_for` is the one that still has to say yes. Whoever changes a friendship locks both households in that order first, and none of it touches a pet.

### What one household can store

Anyone with a start link can log in, so nothing a member sends may grow without end. These limits are far above what a family needs:

- **20 members.** Someone new gets a 400 after that; everyone already in it can always sign in.
- **50 logins per member.** The oldest is signed out.
- **20 devices with notifications.** A new one takes the place of the member's own oldest, or of the household's oldest when they have none. The app subscribes again each time it opens, so the oldest is the one that was away longest.
- **Subscriptions** may only point to the push services of Apple, Google, Mozilla and Microsoft (`PUSH_HOSTS`, matched as the exact host or a subdomain; `jmt17.google.com` is Chrome's beta, dev and canary), with at most 2048 characters for the endpoint, 128 for `p256dh` and 64 for `auth`. The server follows no redirects when it pushes.
- **300 lines in 24 hours** in the diary of a pet in the Meadow, which is never trimmed. Cuddles after that work but aren't written down.

Names, gifts (one a day per member), eggs, treasures and decorations have limits of their own.

### Admin commands

Run in the deployed container (`railway ssh`), after the server has started once:

```
hammi-server new-household "<name>" [--tz Europe/Copenhagen]   makes a household with a new egg, prints its code and invite link
hammi-server households                                        lists id, name, number of members and creation date, never codes
hammi-server new-code <household id>                           replaces the household's code, start key and friend key, prints the new code and its link
```

The egg starts hatching at the household's first sign-in. A new code stops the old one, its invite links and the household's start and friend links from working, also `HAMMI_PASSCODE` for the first household; everyone signed in stays signed in. Codes, keys, tokens and names are never logged.

## Pet state

| Field | Range | Notes |
|---|---|---|
| `fullness` | 0–100 | Drops while awake ~6/h (empty after ~16h), asleep ~2/h |
| `fun` | 0–100 | Drops while awake ~8/h, frozen while asleep |
| `energy` | 0–100 | Drops while awake ~5.5/h; asleep +15/h (+19/h with lights off) |
| `poops` | 0–4 | Each meal schedules a poop 60–120 minutes later |
| `asleep` | bool | |
| `lightsOff` | bool | Turning lights off while Hammi sleeps is a cosy bonus, never required |

**Mood** is derived: `score = avg(fullness, fun, energy) - 8 * poops`. `happy` ≥ 60, `okay` ≥ 30, otherwise `sad`. Sad is the floor.

**Sleep.** Hammi falls asleep at 21:30 local time (`HAMMI_TZ`, default `Europe/Copenhagen`) and wakes at 07:30. During the day it takes a nap if energy drops below 10 and wakes when energy reaches 100. Lights switch back on automatically when Hammi wakes.

**The sitter.** When nobody has done anything for 30 hours, Granny Hazel comes to look after Hammi. An action, gift, hug, new name for the pet, new egg or change of housemate counts. Opening the app doesn't, nor does anything in the Meadow or in Settings that isn't about the pet. 30 hours means that someone who drops by once a day never meets her. She waits until Hammi is awake and it is day, and never comes to an egg.

- **Asking her to come:** **Take a break** in Settings (`POST /api/sitter`) brings her at once, also at night or during a nap, when Hammi wakes up for her. The diary says who asked. It is for the whole household, like the pet.
- **Well cared for:** when she comes, fullness, fun and energy are set to 90, the cage is clean, and any wish or visit is over. A diary line says she came.
- **Time stands still** after that (`sitter_since` in the pet's JSON): no stat drops, and there is no sleep, wish, visit, growing or birthday. The time she was here doesn't count towards the pet's age (`paused_ms`), so nobody misses how it grows up. A special day still shows in the app on its date, but gets no diary line or push if it began while she was here.
- **No notifications** while she is here, and nothing is kept for later.
- **Coming back:** on the LCD she potters about beside Hammi, and a line below says there is no hurry, with a button **I'm back**. That (`POST /api/back`), or anything else someone does, sends her home, with a diary line, and time goes on from there. At night Hammi stays up for a moment first, as if it was woken.
- A pet from before there was a sitter counts from the first tick after the update (`tended_at`).

**Waking Hammi.** A `pet` while Hammi sleeps wakes it up (`groggy` in PetView): yawny but happy to eat, play and cuddle. Each action resets a quiet timer; after 10 minutes with nobody doing anything (5 with the lights off) it falls asleep again. Once it's daytime and energy is at least 10 (morning came, or it was woken from a nap), it just stays awake. The lights stay as they are.

## Life stages

| Stage | When | |
|---|---|---|
| `egg` | until 5 minutes after the first login ("found a little egg") | wobbles, then hatches; nothing happens before anyone logs in |
| `baby` | 0–24h after hatching | |
| `kid` | 24h–96h | |
| `adult` | 96h+ | form chosen once at the transition, permanent |

Adult `form` is picked from what kind of care Hammi got (counters accumulated from hatching until adulthood), never from how much:

| Form | Most care was | Look |
|---|---|---|
| `chonky` | meals + snacks | round, cheeks full of seeds |
| `zoomy` | plays | sporty, headband, always running |
| `fluffy` | cleans | extra fluffy fur, little bow |
| `snuggly` | pets | sleepy eyes, blush, holds a heart (also the tie-break) |

A clean counts for one and a half: every meal makes one dropping and one clean can clear several, so there are never more cleans than meals, and `fluffy` could otherwise never win.

### Secret forms

Four more forms come from a particular, kind way of caring before the pet is 96 hours old. None needs neglect or extra chores: each is something the family can already do for its own sake. If one fits, the pet has that `secretForm` instead; if several fit, the first in this table wins.

| `secretForm` | How | Look |
|---|---|---|
| `starry` | at least 7 wishes granted | cape that flutters, holds a twinkling star |
| `curious` | has eaten all six foods and played all three games | explorer hat, round glasses, neckerchief |
| `blossom` | balanced care: of food (meals + snacks), plays, cleans and cuddles, the least is at least 4 and at least half of the most | peeks out of a flower |
| `dreamy` | lights off from midnight or earlier until the morning on at least 3 nights, and ordinary care: at least 4 times food, and at least 4 plays and cuddles together | nightcap, cuddles a moon |

`form` is still set, to what the pet would have been without the secret. Versions of the app from before the secret forms show that one, and so does an app that doesn't know a `secretForm` yet. A pet that is already an adult never changes, and there is no backfill.

The game never explains these rules. How to play says that a few forms are secret, and the album hints at them. `cargo test every_form -- --nocapture` prints how often each form comes up in 1000 made-up households with ten kinds of habits.

### Fur colours

Every new egg has a `fur`, picked by the server when the egg is laid and kept for life. It shows from hatching; until then the API says null, so that it stays a surprise.

A colour fills the whole body in soft pastels: a coat, darker ears and brow, and pink cheeks on both sides of the face. Cheeks never cover the eyes or mouth, and go below `curious`'s glasses. Honey, snow and cocoa are alike in markings and differ in how light they are; the others have markings of their own, so no two differ by hue alone. With the lights off, and in the Meadow at night, each colour has a dim shade of itself, darker than the light outline and face. A hug's arm has the colour of its own pet.

| `fur` | Chance | Look |
|---|---|---|
| `honey` | 25% | butter yellow |
| `snow` | 22% | white |
| `cocoa` | 22% | milk brown |
| `marmalade` | 18% | apricot with stripes at the sides |
| `cookie` | 8% | cream with brown-grey ears, rings round the eyes and a dipped bottom |
| `midnight` | 4% | periwinkle blue with little stars |
| null | 1% | the original look, see below |

**The original look** is what every pet had before the colours: no tint and no cheeks, pixel for pixel. Those pets have no `fur`, and one egg in a hundred gets none either. It is stored as null, not as a colour of its own, so that older versions of the server can still read the pet. An app that doesn't know a colour also shows the original look. What pets wear has colours of its own, whatever the fur: pink petals, a lavender nightcap, a red scarf and a red cape.

### The album

The album belongs to the household and shows every form and colour it has raised, with a hint and only a silhouette for the rest. The original look has its own tile, `Original` ("The very first of its kind"), and pets without a `fur` count there. It opens from the diary, next to the treasure box. Nothing is stored for it: it is worked out from the household's pets, at home and in the Meadow. A form counts once a pet has grown into it, a colour once the pet has hatched. A pet with a `secretForm` counts for that one only. Tapping a found one shows who it was.

When a pet is the household's first of its form, each phone that opens the app before it is 7 days old plays the growing-up hop once, with a line that links to the album. There is no push about it.

## New eggs and the Meadow

**The egg.** From 14 days after hatching, an adult pet's household is offered a new egg (`eggOffered`). It sits beside the pet on the LCD and as one quiet line below the device. There is no badge, no reminder and no expiry, and ignoring it changes nothing. It is hidden while the lights are off, and when a present and a cake need the room.

The diary line ("A new egg turned up beside Hammi 🥚") and the push come from crossing 14 days within a tick step, not from anything stored, so a pet that was already older when this shipped gets the egg without either.

**Accepting** takes a name (1–16 characters, nothing filled in), and then asks where the grown-up pet should live: **Stay here with the little one** (first, and chosen already) or **Move to the Meadow**. When someone already lives at home with it, the question is which of the two stays, the one who lives there now chosen already; the other lives in the Meadow. One transaction, under the pet row's lock, sets `moved_to_meadow_at` (and `housemate_since` for the one who stays), inserts the new pet and writes a diary line for both. The new egg counts as found, so it hatches after 5 minutes. On the second step only a press that began at least 600 ms after it appeared counts, and a press that came too soon starts the wait again, so tapping on after Continue or holding Enter can't answer it. Both steps share the same rows, so the sheet keeps its size: "Not yet" takes the place of Continue, and the button that starts the egg is never where Continue was. If the answer to accepting gets lost, the app looks up the state and shows what came of it. The request names the pet it is about and the housemate the app showed: of two people choosing at once, the second gets a friendly 409. Older apps send `POST /api/egg`, which knows only the Meadow, and is what their screen says. The app itself uses `POST /api/egg/start`, so that an older server that is still running refuses it instead of overlooking `stays`.

**The farewell** is only for a pet that goes to the Meadow. Every phone that has the app open sees it hop, walk off to the right as the Meadow slides in, and then the new egg. About 6 seconds, happy rather than sad. With reduced motion the pet stands still beside a heart instead.

### The housemate

The words and pictures never say goodbye here: the family grows, and the grown-up pet becomes a big sibling. There is one housemate at a time.

- **On the LCD** it potters about on the right, in its own looks, while the little one keeps to the left. It sits by an egg with an arm around it, and sleeps under its own blanket when the little one sleeps. Presents, the egg, the cake and food come first: with little room it peeks in from the side. While a visitor is here it steps out of view, and comes back afterwards. Below the device one line says who it is.
- **It needs nothing.** It is frozen like the pets in the Meadow: never ticked, always happy, no notifications. The buttons, stats, badges and thought bubbles are the little one's.
- **A hug** has a button like the visitor's, and a tap on the housemate does the same. The first one of the local day gives the little one 10 fun and a diary line, whoever the housemate is (`hugged_on`, a column because an older server would drop it from the pet's JSON); after that it only plays the animation. Nothing says that a hug was missed. An egg or a sleeping pet can't be hugged.
- **Coming and going.** In the Meadow anyone can be asked to **Come home**, and the housemate can **Go out to the Meadow**, any time and as often as anyone likes. When someone lives at home already the two swap, and the card says so before. The request names who the app thinks lives at home, so of two people choosing at once the second gets a 409, unless they chose the same. Both diaries get a line, and there is no push. Whenever a grown-up goes to the Meadow, the app and the diary say that it is there and can come home whenever you like, not that it left.
- **Visits.** The housemate doesn't visit from the Meadow. Asking a visitor to come home ends its visit, and its present stays. New eggs can take after it.
- **An older server** sees a pet in the Meadow with a column it doesn't know, so running side by side or going back loses nothing. The Meadow's API lists the housemate too, for older apps. Friends learn nothing about it.

### The Meadow

**The Meadow** opens from the flower in the top left corner. Pets there are frozen: never ticked, no needs, no notifications, always happy, and nothing changes or deletes them. Cuddles only add diary lines (merged as usual), and their diary is never trimmed (the app shows its newest 500 lines). The scene is a wider LCD that scrolls sideways once it is crowded, with pets at three depths pottering about; from 21 to 7 by the device's clock they sleep in the grass. Tapping a pet, or its name below, shows its form, colour, dates, age when it moved, favourite food if known, its diary, and buttons for a cuddle and to come home. The housemate's name is there too, for its diary and to let it go out.

**What carries over:** the treasure box, and the daily gift, which stays one per member per day even with a new pet. Birthdays, special days, wishes and notifications follow the current pet.

### Family traits

An egg laid when a pet makes room for it has a 60% chance of taking after one of the household's grown-ups, in the Meadow or at home, picked at random (`takes_after` in the pet's JSON). It is one small thing, only for looks and fun, never a stat:

| Trait | When the elder has it | Shows |
|---|---|---|
| the same favourite food | it was found out | the line when the favourite is discovered ends in "just like Stella's!" |
| a patch in the elder's colour over one ear (`patch`), in the colour of its ears; the original grey from an elder without a `fur` | the egg has another colour | from hatching, with a diary line |
| the habit of the elder's `form` (`habit`): stuffs its cheeks, makes a little dash, washes its face, blows a heart | it grew up | from kid on, with a diary line; now and then on the LCD |

One of those that apply is picked, all equally likely. It is told once, in that one line. Until it shows, the API says null. A grey patch is stored as `honey` with `grey: true` beside it, which older versions of the server can read; the API then says `greyPatch: true`. An older app doesn't know that and draws a honey patch. The egg's own `fur` is picked as always, and a patch doesn't count in the album, so rare colours stay rare. Eggs and pets from before this have no trait, and the first egg of a household has nobody to take after.

### Visitors

Now and then someone drops by, from the Meadow or a friend's pet (not an egg), all equally likely: every clock minute between 9 and 18 local time there is one 1-in-1500 chance, however often anyone looks, but not within 4 days of the last visit, so about once a week however many there are. Never while Hammi is an egg, asleep, woken from its sleep, low on energy (30 or less) or in the dark. The visitor potters about beside Hammi for 2 hours, or until Hammi falls asleep or the lights go out, and is away from the Meadow meanwhile. A diary line says it came. There is no push.

**A friend's pet** is only a picture of it, taken when it comes: at home it stays as it is, and can be looked after as always. Its own diary says where it went ("Pip went to see Hammi at Home").

**No news of who was looking.** Actions move the pet forward, and so does a look when something has happened, so whatever a friend hears must not depend on when that is. The chance of a visit is rolled once per clock minute, by whatever saves the pet first in it; a visit counts from that whole minute; and its line reaches the friend 2 minutes later, with that time on it, when the ticker has been by in any case. A hug's line keeps to the time the visit was due to end, plus the same 2 minutes, also when the lights went out before. What remains is coarse: a hug says that someone was there during that visit, and a next visit that the last present was opened.

**A hug.** While someone is here, a Hug button beside the line below the device lets Hammi hug them, with an animation for both. The first hug of a visit gives Hammi 10 fun and a diary line; a friend's pet gets the same at home, once the visit was due to end. Hugs after that only play the animation. It doesn't wake anyone, count as care or grant a wish. A visitor from the Meadow is always happy already. The app never says how the visiting pet is doing, or that a hug was missed. Tapping the screen still cuddles Hammi itself.

When it leaves, it leaves a **present for the household**. It waits as long as it takes, also through a new egg (it comes back into view once that hatches), and whoever opens it first gets their name on it (`POST /api/present`; for anyone after that it is a 409).

The latest visit is all that is stored (who, until when, whether the present is opened and whether they hugged), and the next one can't begin before the present is opened. So there is never more than one visitor or one present, also after the server was down for months. For the Meadow it is `visit` in the pet's JSON. For a friend it is in `friend_visits`, because a server from before friends would look for the visitor in the Meadow.

What a friend's pet brings home, a diary line or the fun of a hug, waits in `outings` until its own household's next tick picks it up under its own lock. So nobody ever holds the locks on two pets, and it counts exactly once, also with two servers or after a restart. It is dropped if the pet has moved to the Meadow or the friendship has ended.

**Next to the daily gift.** They are separate: the daily gift is one per member per day from Hammi, the visitor's present is one per visit for everyone together, and neither uses up or delays the other. The app shows one at a time, in the same place, today's gift first. During a visit the LCD has no room for the egg, the cake and the present; their lines below the device stay.

### Decorations

Any member can put the household's treasures in the Meadow, move them and take them back, with **Decorate** below the scene. Tapping a treasure puts it in view; after that it is dragged, moved with a tap on another spot, or with the arrow keys (Delete takes it back). Each kind can stand there once.

A treasure never leaves the treasure box: `decorations` only says where it stands, in thousandths from left to right and from the hills to the front, so it holds for every screen and a growing Meadow. Of two people moving the same one, the last wins. The app shows a change at once and saves them one by one; one that can't be saved goes back, with a line that says so.

## Actions

All actions are `POST /api/action` with `{ "type": ..., ... }`. `pet` is the id of the pet the action is meant for; if that one has made room for a new egg the answer is 409 and the new egg is left alone. Without `pet` (older versions of the app) the action goes to the current pet as long as it is the household's first; after that it is 409 too, so an old app never touches a pet it doesn't know about. Reopening it loads the new version. Each returns the new state plus a `reaction` the client animates.

| `type` | Effect | Reactions | Allowed while asleep |
|---|---|---|---|
| `meal` | fullness +35, schedules a poop | `yum`, or `full` (refused when fullness ≥ 95) | no → `asleep` |
| `snack` | fullness +8, fun +12 | `yum` | no → `asleep` |
| `play` | body `{ "won": 0..5 }`. fun +10 + 6·won, energy −8 | `happy` | no → `asleep` |
| `clean` | poops = 0 | `clean`, or `nothing` if already clean | yes |
| `pet` | fun +5 (care counter at most once per 10 min) | `love` | yes → `yawn`, wakes Hammi up (see Sleep) |
| `lights` | toggles lightsOff | `lights_off` / `lights_on` | yes |

Actions on an `egg` return reaction `egg` and change nothing, except `pet` (`love`).

**No spamming, no timers.** Nothing is ever disabled; Hammi just reacts like a hamster that's had enough:
- `snack`: at most 3 per rolling hour; the 4th returns `full` and changes nothing. Snacks count towards the adult form at most once per 30 minutes.
- `pet`: fun +5, +3, +1, then +0 for further cuddles within a 10-minute window. Always reacts `love`.
- Diary: a repeat of the same line by the same player within 30 minutes updates the previous line to "… (×N)" instead of adding a new one.

`play` also takes `"game": "leftright" | "catch" | "jump"` (default `leftright`), used only for the diary line ("Emil played Seed Catch with Hammi and won 4/5").

## Food

`meal` and `snack` take `"food"`; choosing Meal or Snack opens a food picker on the LCD. All foods of a kind have the same effect; the choice is flavour, plus Hammi's favourite.

| Kind | `food` | Name | Diary |
|---|---|---|---|
| meal | `seeds` (default) | Seed mix | "fed Hammi a bowl of seed mix" |
| meal | `carrot` | Carrot | "fed Hammi a carrot" |
| meal | `corn` | Corn | "fed Hammi some corn" |
| snack | `sunflower` (default) | Sunflower seed | "gave Hammi a sunflower seed" |
| snack | `strawberry` | Strawberry | "gave Hammi a strawberry" |
| snack | `peanut` | Peanut | "gave Hammi a peanut" |

A food of the wrong kind (e.g. a meal with `strawberry`) is a 400.

**Favourite food.** Each Hammi gets one secret favourite out of the six, picked at random the first time it eats. Eating it gives extra fun +8 and reaction `favourite` (a wish still wins: `delighted`). The first time it's eaten, the diary says "Emil found out Hammi's favourite food is strawberries!" and from then on `favouriteFood` is set in PetView; until then it is null.

## Mini-games

All run on the client and report a score of 0–5 as `won`. Choosing Play opens a picker on the LCD.

| `game` | Name | How it plays | Score |
|---|---|---|---|
| `leftright` | Left or Right | Guess which way Hammi will turn, 5 rounds | rounds guessed |
| `catch` | Seed Catch | Seeds fall for 20 s; move Hammi left/right (A/B or tap screen halves) to catch them | caught seeds / 3, max 5 |
| `jump` | Wheel Run | Hammi runs on a wheel, pebbles scroll in; tap (B or screen) to jump. Ends at the first hit or after 20 pebbles | pebbles cleared / 4, max 5 |

## Surprises

**Wishes.** While Hammi is awake between 09:00 and 20:00 local and has no wish, each clock minute there is one 1-in-240 chance, however often anyone looks (about one wish every four hours), that it starts wishing for one of: `meal` (only if fullness < 80), `snack`, `play` (only if energy > 20), `clean` (only if poops > 0), `pet`. A wish lasts 2 hours, then fades with no penalty. Doing the wished-for action (with a non-refused reaction) grants it: extra fun +15, reaction `delighted` instead of the normal one, and a diary line "Emil granted Hammi's wish for a snack".

**Daily gift.** Once per local day per member, Hammi has found something. `POST /api/gift` claims it, with the same `pet` rule as actions: the server picks one of 20 treasures (`acorn`, `sunflower`, `pebble`, `clover`, `feather`, `button`, `shell`, `ribbon`, `star`, `key`, `berry`, `leaf`, `marble`, `bell`, `heartstone`, `crown`, `mushroom`, `teacup`, `pinwheel`, `lantern`). `crown` is rare (2%); otherwise items not yet in the treasure box are favoured (70% when any remain). The app says how many treasures it can draw (`known`, in the order above); without it the server sticks to the first 16, with the odds they always had. The treasure box is shared by the household.

Four more (`daisychain`, `pinecone`, `nest`, `dandelion`) only come from visitors, who favour the ones not found yet in the same way.

**Birthdays.** Every 7 days after hatching Hammi has a birthday: a diary line, a milestone push ("Hammi is 2 weeks old today! 🎂") and `celebration` is set for that local day.

**Special days.** Each household has a list of dates with a message. `HAMMI_CELEBRATE` sets it on the first start, as `MM-DD|message` separated by `;` (e.g. `05-21|Happy birthday, love! 💐;08-14|Happy anniversary! 💕`). On that local date `celebration` carries the message, the diary gets it, and a milestone push goes out in the morning.

**Seasonal hats** are client-only, from the device's local date: pumpkin Oct 24–31, Santa hat Dec 1–26, party hat Dec 31–Jan 1, heart Feb 14. A celebration (cake + party hat) takes precedence.

## Notifications

The server checks once a minute and sends at most one push per 90 minutes. Each kind has a 4-hour cooldown. No pushes between 22:00 and 08:00 local time, while Hammi is asleep, or while the sitter is here. All copy is gentle, never guilt-tripping.

| Kind | Trigger | Copy |
|---|---|---|
| hungry | fullness < 25 | "Hammi's tummy is rumbling 🌻" |
| bored | fun < 25 | "Hammi wants to play with you!" |
| tidy | poops ≥ 3 | "Hammi's cage could use a little tidy 🧹" |
| hatched | egg hatches | "Hammi hatched! 🐣" |
| grew | stage change | "Hammi grew up a little! 🎉" |
| wish | a wish starts | "Hammi is daydreaming about a sunflower seed 💭" (copy per wish) |
| birthday / special day | see Surprises | |
| new egg | the pet passes 14 days | "Hammi is 2 weeks old today! 🎂 There's a new egg too, whenever you like 🥚" (one push with the birthday) |

Milestone pushes (hatched, grew, birthday, new egg, special day) are queued through quiet hours, unless the sitter comes, and ignore the 90-minute limit.

## API

All `/api/*` routes except `code`, `login`, `start`, `start/check`, `health` and `push/key` require `Authorization: Bearer <token>`. JSON field names are camelCase.

```
POST   /api/code            { code } → { name, code, members: string[] }   the household; 401 on a wrong code, 429 after too many
POST   /api/login           { passcode, name } → { token, name }      `passcode` is the code; 401 and 429 as above
POST   /api/start/check     { key } → 204 when the start link works. 401 on a wrong key, 429 after too many wrong ones or too many new households
POST   /api/start           { key, token, household, name, egg, tz } → { token, name }  makes a household and logs in with `token`, 32 random bytes in hex from the app; the same one again makes nothing new. 401 on a wrong key, 429 after too many wrong ones or too many new households
GET    /api/household       → { name, code, startKey }
POST   /api/household       { name } → { name, code, startKey }                  renames the household, 1–32 chars
GET    /api/state           → PetView
POST   /api/action          { type, pet?, won?, game?, food? } → { state: PetView, reaction }  409 if `pet` has made room for a new egg
POST   /api/gift            { pet?, known? } → { item, isNew, state: PetView } 409 if already claimed today, or as for action
POST   /api/hug             { pet, housemate? } → PetView              hugs the visitor, or the housemate with this id; 409 if that one isn't here (any more), or as for action
POST   /api/sitter          → PetView                                  asks the sitter to come now; changes nothing when she is here, 409 for an egg
POST   /api/back            → PetView                                  takes over from the sitter; changes nothing when she isn't here
POST   /api/present         → { item, isNew, state: PetView }          a visitor's present; 409 if there is none (any more)
GET    /api/album           → { pets: { id, name, form, secretForm, fur, patch, hatchedAt, movedAt, favouriteFood }[] }  every hatched pet, first one first; movedAt is null for those at home
GET    /api/treasures       → { items: { item, count, firstFoundBy, firstFoundAt }[] }  found items only
POST   /api/rename          { name, pet? } → PetView                   1–16 chars, not only invisible ones; 409 as for action
POST   /api/egg/start       { pet, name, stays, housemate } → PetView  a new egg; `pet` stays as the housemate or moves to the Meadow; 409 if it already has, no egg is offered, or `housemate` isn't who lives at home (null for nobody)
POST   /api/egg             { pet, name } → PetView                    the same for older apps: `pet` moves to the Meadow
POST   /api/housemate       { pet, insteadOf } → PetView               who lives at home from now on, null for nobody; 409 if `insteadOf` isn't who does now, 404 if this household has no such former pet
GET    /api/meadow          → { pets, decorations: { item, x, y }[] }  pets as in the album, but only former ones, the housemate too; x and y are 0–1000
POST   /api/decorate        { item, at: [x, y] | null } → { decorations }  places, moves or (null) takes back; 404 if the household doesn't have the treasure
GET    /api/meadow/{id}     → { events }                               the newest 500 diary lines, newest first
POST   /api/meadow/{id}/cuddle → { events }                            404 if this household has no such pet there
GET    /api/friends         → { key, friends: { id, name }[], requests: { id, name }[], ask }  `key` is for the friend link; `ask`: nobody has answered yet whether to ask who gave them the egg
POST   /api/friends/check   { key } → { name, is: "new" | "friends" | "own" }  whose friend link it is; 404 on a wrong key, 429 after too many wrong ones
POST   /api/friends         { key } → (as GET)                         be friends; 400 for your own link, 409 without room, 404 and 429 as above
POST   /api/friends/ask     { yes } → (as GET)                         ask who gave them the egg, or never do; 409 when too many are waiting there
POST   /api/friends/answer  { id, yes } → (as GET)                     answers a request; 409 without room
POST   /api/friends/end     { id } → (as GET)
GET    /api/push/key        → { publicKey }                            VAPID public key, base64url
POST   /api/push/subscribe  PushSubscription JSON (endpoint, keys.p256dh, keys.auth) → 204
POST   /api/push/unsubscribe { endpoint } → 204
GET    /api/health          → "ok"      503 when Postgres does not answer
```

```ts
type PetView = {
  id: number;                 // a new egg has a higher one
  name: string;
  stage: "egg" | "baby" | "kid" | "adult";
  form: "chonky" | "zoomy" | "fluffy" | "snuggly" | null;
  secretForm: "blossom" | "dreamy" | "curious" | "starry" | null; // shown instead of form
  fur: "honey" | "snow" | "cocoa" | "marmalade" | "cookie" | "midnight" | null; // null in an egg and for the original look
  patch: (a fur) | null;      // see Family traits, once it shows
  greyPatch?: true;           // the patch is the original grey, also on album and meadow pets and visitors
  habit: (a form) | null;
  hatchesAt: string | null;   // ISO 8601, only while egg
  ageDays: number;            // days since hatching, fractional
  fullness: number;           // 0–100 integers
  fun: number;
  energy: number;
  poops: number;              // 0–4
  asleep: boolean;
  groggy: boolean;            // woken up past its sleep, dozes off again if left alone
  lightsOff: boolean;
  mood: "happy" | "okay" | "sad";
  serverTime: string;         // ISO 8601
  events: { at: string; who: string; text: string }[]; // newest first, max 30
  wish: "meal" | "snack" | "play" | "clean" | "pet" | null;
  celebration: { kind: "birthday" | "special"; text: string } | null;
  giftAvailable: boolean;     // for the requesting player
  favouriteFood: "seeds" | "carrot" | "corn" | "sunflower" | "strawberry" | "peanut" | null; // once discovered
  eggOffered: boolean;        // a new egg is waiting
  visitor: (a pet as in the album) | { id: 0, name, from, stage, form, secretForm, fur, patch } | null; // here right now, from the Meadow or a friend; `from` is the friend's household
  housemate: (a pet as in the album) | null; // a former pet that lives here too
  presentFrom: string | null; // the name of the visitor whose present is waiting
  sitter: string | null;      // who looks after the pet while everyone is away
};
```

A request to `/api` that takes longer than 30 s is answered with 503.

## HTTP

The server serves the built web app too. Vite's hashed files under `/assets` are cached for ever (`immutable`), and a missing one is a 404. Every other static path is `no-cache`, and a path that isn't a file gets `index.html`. Text responses over 1 KB are compressed, images are not. Every response has `nosniff`, `Referrer-Policy: no-referrer` and a `Content-Security-Policy` that only allows the app's own origin and no framing.

The service worker keeps the last page and its assets for offline use. It serves hashed assets from that cache without asking the server again, and drops those of older builds when it sees a new page.

**Opening.** `early.js` asks for `/api/state` while the app itself still downloads, and the app takes that answer as its first one, so the pet shows a round trip sooner. Without an answer from it, the app asks by itself.

**The LCD** ticks 12 times a second, and every frame during a mini-game. Between ticks the app sleeps, and a tick that gives the same picture isn't painted again, so an open screen costs little battery. A hidden app neither draws nor asks for the state.

## Configuration

| Env var | Default | |
|---|---|---|
| `PORT` | `8080` | |
| `DATABASE_URL` | — | required, Postgres |
| `LEGACY_SQLITE_PATH` | `DATABASE_PATH` | first start only: SQLite database to import, empty for a new egg. `DATABASE_PATH` is `/data/hammi-v2.db` in the container; without either the server refuses to start |
| `LEGACY_ALLOW_STALE` | — | first start only: the exact `last_tick` of an old pet to import although it isn't from the last hour. The error that refuses it shows the value; remove it afterwards |
| `HAMMI_PASSCODE` | — | first start only, and required then: the first household's code |
| `PUBLIC_URL` | `https://hammi.thaudal.com` | where the invite link from `new-household` points |
| `HAMMI_TZ` | `Europe/Copenhagen` | first start only: sleep schedule and quiet hours |
| `VAPID_PRIVATE_KEY` / `VAPID_PUBLIC_KEY` | — | generate with `hammi-server gen-vapid`; push is disabled when unset |
| `VAPID_SUBJECT` | `mailto:hammi@example.com` | |
| `PUSH_HOSTS` | Apple, Google, Mozilla and Microsoft | hosts that a push subscription may point to, separated by spaces |
| `STATIC_DIR` | `../web/dist` | `/app/web` in the container |
| `HAMMI_CELEBRATE` | — | first start only: special days, see Surprises |
| `HAMMI_SPEED` | `1` | time multiplier for local testing (e.g. `60` = one hour per minute) |
