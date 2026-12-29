# hammi

*Hammi* is a Tamagotchi-inspired pet hamster you keep on your phone. It hatches from an egg, grows up over four days, and gets hungry, bored and sleepy in real time, even when the app is closed. Everyone in the household shares the same Hammi. After two weeks a new egg turns up, and whenever you like, the grown-up pet becomes its big sibling at home, or lives in the Meadow and can be visited there. Now and then someone from the Meadow comes by with a present, and so do the pets of households you are friends with.

It's a gentle game: if Hammi is neglected it only gets sad, and it cheers up as soon as someone looks after it again. If nobody has time for a day or so, Granny Hazel comes to look after it until you're back.

Game rules, API and configuration are in [docs/DESIGN.md](docs/DESIGN.md).

## Run locally

```sh
# a throwaway Postgres, also used by the tests
docker run -d --name hammi-test-pg -p 55432:5432 -e POSTGRES_PASSWORD=hammi postgres:18

# terminal 1: the server, with time running 60x faster
cd server
# (the empty LEGACY_SQLITE_PATH means: no old pet to import, start with a new egg)
DATABASE_URL=postgres://postgres:hammi@localhost:55432/postgres LEGACY_SQLITE_PATH= HAMMI_PASSCODE=hammi HAMMI_SPEED=60 cargo run

# terminal 2: the web app with hot reload, proxying /api to :8080
cd web
bun install
bun run dev
```

Log in with the code `hammi` and any name.

Push notifications need VAPID keys: run `cargo run -- gen-vapid` in `server/` and export the two printed variables before starting the server. Browsers only allow push on `localhost` or HTTPS.

Time the hot paths with `scripts/bench.sh`, which needs the same Postgres. `FUZZ_CASES=100` (with any `FUZZ_SEED`) makes `cargo test --release` in `server/` and `bun test fuzz` in `web/` try that many times more random cases.

Run the tests with `cargo test` in `server/`. They create their own databases in the Postgres above; set `TEST_DATABASE_URL` to use another one. `bun test` in `web/` checks that every body can win the mini-games.

## Deploy (Railway)

One service built from the root `Dockerfile`, with these settings on the service itself (Railway no longer reads a `railway.json`): healthcheck path `/api/health`, restart on failure, one replica.

1. Add a Postgres database to the project and set `DATABASE_URL` on the service to it.
2. Set `HAMMI_PASSCODE`, `VAPID_PRIVATE_KEY`, `VAPID_PUBLIC_KEY` and `VAPID_SUBJECT` (`mailto:you@example.com`).
3. Generate a domain and open it on your phone, then use **Add to Home Screen** (iOS needs this for notifications).

For another household, with its own Hammi, share a new egg from Settings. Or run `hammi-server new-household "<name>"` in the running container (`railway ssh`) and send them the invite link it prints. If a link ends up in the wrong hands, `hammi-server new-code <household id>` replaces the household's code and both its links.

On its first start the server fills an empty Postgres. The image looks for the old SQLite database at `/data/hammi-v2.db` and refuses to start if it isn't there, so an existing pet is never replaced by a new egg. It also refuses a database whose `-wal` file is missing, or whose pet was last saved more than an hour ago; the error says how to import such a pet anyway. For a new installation without an old pet, set `LEGACY_SQLITE_PATH` to an empty value.
