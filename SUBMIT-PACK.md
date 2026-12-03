# CallPool — Submission Pack (Solana Perps & Prediction Markets Hackathon)

**Project name:** CallPool

**One-line description:** Parimutuel prediction markets on Solana — create a market, bet SOL into outcome pools, and winners split the whole pool (minus a 2% fee).

**Program ID (devnet):** `7goqdLXkWSCFcTYqNmiqYBQBRmsYskVJJy1Y3etoiqrs`
**Deploy tx:** `4Ciu6JHXjfAaPtVrbmS7vGZ8VTC6sXEyFW6MkSnTbFnVAeVby7j6NFB8AEryzGZooiY2eM4AezEbouHbdWSL39Gh`
**Explorer:** https://explorer.solana.com/address/7goqdLXkWSCFcTYqNmiqYBQBRmsYskVJJy1Y3etoiqrs?cluster=devnet

## Long description

CallPool is a parimutuel prediction market protocol built natively on Solana. Anyone can
create a market — a question with 2–4 outcomes, a betting close time and a resolution
deadline. Bettors place SOL bets into per-outcome pools held in a program-derived vault.
After betting closes, the market creator resolves the winning outcome; winners then claim a
proportional share of the *total* pool (parimutuel math: your payout is
`your winning stake × total pool ÷ winning pool`), minus a 2% protocol fee that accrues in a
fee vault. If the creator never resolves by the deadline, anyone can cancel the market and
every bettor reclaims a full refund — funds are never stuck and never custodied by an
operator.

Parimutuel markets need no market maker, no order book and no liquidity bootstrapping: the
crowd's own stakes are the payout fund, so any long-tail question ("Will it rain in Jakarta
tomorrow?", "Will this proposal pass?") can have a market the moment one person cares enough
to open it.

**Why Solana:** sub-cent transaction fees make small-stakes markets viable; 400 ms slots let
betting run close to the event and settle in the same minute; and because markets, pools and
positions are plain Solana accounts/PDAs, any front-end, bot or other program can read pool
state and compose on top.

**What was built during the hackathon:**
- A native-Rust Solana program (solana-program, no Anchor) implementing the full lifecycle:
  config init, market creation, betting, resolution, cancellation with refunds, parimutuel
  claims with fee accounting, and fee withdrawal — with PDA vaults for pooled funds and
  per-bettor position accounts.
- A TypeScript client that runs the complete loop against devnet end-to-end (create →
  two bettors on opposing outcomes → resolve → winner claims, loser claim correctly
  rejected), printing every transaction hash and before/after balances; a recorded run is
  included as evidence.
- A zero-dependency static web viewer that reads any market account directly from devnet
  RPC and renders question, pools, implied payout multiples and status.

**Tech used:** Rust + solana-program 2.2 (cargo build-sbf, Agave 2.2.20 toolchain),
TypeScript + @solana/web3.js on Node 24, Solana devnet, hand-rolled account/instruction
byte layouts mirrored between the Rust program and the TS client.

## Evidence (devnet transactions)

| Step | Transaction |
|---|---|
| Deploy program | `4Ciu6JHXjfAaPtVrbmS7vGZ8VTC6sXEyFW6MkSnTbFnVAeVby7j6NFB8AEryzGZooiY2eM4AezEbouHbdWSL39Gh` |
| InitConfig | `514cUjnDdC3fvynmNxeQyM8Ydrzhb4a1RMMkPm4rk6DhBH6urS7YPoHoJCtoitdkQgCJbj1EdiWfimnDzLQ6p1bD` |
| Create market | `CnJ1j3yM8ZtaYQUh2p8iLGDPkYkA6q9GLxMjEpcAhSaER7GR4tQpvcQGthG5SW91ErspfJWxAWCAZ1easy57Bnw` |
| Bet 0.30 SOL → Yes | `5XTrFZpgGvGRH8N4wsUbagba3TzWakvBANARJSNybjHA6LCdjaEuHc28zDR12isn6ecaCuRYuRf4c4aVsnG6ZWqj` |
| Bet 0.20 SOL → No | `4E7a3yK8Y5BMYo8s3TS8gac9QCMiDh13apJhPL76vUU5Dm2EpeXN1C3BtE6DTUTMjTRMdeg14B6aoEoRZ59URKY5` |
| Bet 0.10 SOL → Yes | `4NdsWod9wBVh2DUQXsWvZorEbgQuqzSWb8bsNDj8Ph22no58GRogJW9mNPbTyn2CoVvkjEVGwZjFcT9dAgVekDCG` |
| Resolve (Yes wins) | `U6b2mnUXfZR3wKtJ8pksibnbeMLdmMx9u3wX1ZkYPLFwWkGM3ND35QrbQKymMCxrTbjuFkQQKjUghVBPLGtBN1p` |
| Winner claim (0.441 SOL net) | `pH4onvGhjjuD1G1GGuebaDwgLAPxa9Fh2k9Uyr9Ay7nU86mRq2dV99SPGb3UtcRDaP4z5M4VbbXxkVQdZJFNsQ7` |
| Winner claim (0.147 SOL net) | `5QxG7AwBFYCPnLPkBWbvzUWRm13aC4R8oaAituhaJZTf7pHupdEmH8Q1FTcvPnm3TDxie1zLrLSrDByEUzcokCrk` |

Full recorded run: `evidence/loop-run.txt` in the repository.

**Devnet run (completed 2026-12-04):** the full loop above ran on Solana devnet
against the deployed program and matched the local proof exactly — pools
0.40/0.20 SOL, winner payouts 0.441 SOL and 0.147 SOL gross of claim fees,
protocol fees exactly 0.012 SOL, loser claim rejected with 0 payout. Market:
`ExJRtwbxCH4rMKAs4UkXq29sEdq6gCbzLfhjHpy1x1nG`. Full recorded run:
`evidence/loop-run.txt` (its header documents the one transport adaptation our
sandbox required: HTTP polling instead of websocket confirmations).

**Local end-to-end evidence (added 2026-12-03):** the complete loop was also
executed locally against the compiled program on an in-process SVM (LiteSVM),
with lamport-exact results — pools 0.40/0.20 SOL, winner payouts 0.441 SOL and
0.147 SOL, protocol fees exactly 0.012 SOL, loser claim correctly rejected.
Recorded run: `evidence/local-loop-run.txt`. (The local `solana-test-validator`
cannot run in our build sandbox — UDP is blocked there — so the in-process SVM
was used for the local proof.)

## Demo instructions

1. Clone the repo; `cd client && npm install`.
2. Point `BURNER_FILE` at any funded **devnet** keypair JSON (secret key array or base58),
   or place `deployments.json` (program id) at the repo root — one is included.
3. `node callpool.ts` — watch it create a market, bet from two fresh wallets, resolve and
   pay the winners, with Solana Explorer links for every step.
4. Open `web/market-viewer.html`, paste the market address printed by the demo, and see the
   pools read live from devnet.

## Links

- GitHub: https://github.com/miftaqun/callpool
- Live demo: the recorded devnet run + web viewer (instructions above)
