# CallPool

**Parimutuel prediction markets on Solana — pool your SOL, call the outcome, winners split the pool.**

CallPool is a native-Rust Solana program (no Anchor) plus a TypeScript client, built for the
Solana "Perps and Prediction Markets" hackathon. Anyone can create a market, bet SOL into
per-outcome pools, and — once the market resolves — winners claim a proportional share of the
*entire* pool, minus a 2% protocol fee.

- **Program ID (devnet):** `7goqdLXkWSCFcTYqNmiqYBQBRmsYskVJJy1Y3etoiqrs`
- **Network:** Solana devnet only
- **Deploy tx:** `4Ciu6JHXjfAaPtVrbmS7vGZ8VTC6sXEyFW6MkSnTbFnVAeVby7j6NFB8AEryzGZooiY2eM4AezEbouHbdWSL39Gh`

## How parimutuel betting works

There are no odds set by a house and no counterparty. All bets on all outcomes go into one
pool per market. If you bet `s` lamports on the winning outcome and the winning pool holds
`W` lamports out of a total pool `T`, you receive:

```
payout = s * T / W        (minus a 2% protocol fee)
```

Your return therefore depends on how the crowd splits its money: being right *and*
contrarian pays best. Losers' stakes fund winners' payouts exactly — the program is a pure
redistribution mechanism with a small fee.

## Lifecycle

1. **Create** — a creator opens a market: a question, 2–4 outcomes, a betting close time and
   a resolution deadline. Funds live in a program-derived vault (PDA).
2. **Bet** — anyone bets SOL on any outcome before close; each bettor's positions are tracked
   in a per-(market, bettor) PDA.
3. **Resolve** — after close, the creator (acting as the demo oracle) declares the winning
   outcome. If the resolution deadline passes with no resolution, anyone can cancel the
   market and every bettor reclaims a full refund.
4. **Claim** — winners withdraw their parimutuel share; the 2% fee accrues in a fee PDA that
   the protocol authority can claim.

## Why Solana

- **Cost:** a full market lifecycle (create + bets + resolve + claims) costs a few thousand
  lamports per transaction in fees, so small-stakes markets are economically viable.
- **Speed:** 400 ms slots mean betting can stay open close to the event and resolve/claim
  in the same minute.
- **Composability:** markets, pools and positions are ordinary Solana accounts/PDAs, so any
  other program or UI can read pool state and build on top (front-ends, bots, aggregators).
- **No custody:** pooled SOL sits in a program-owned PDA vault; no operator can move funds
  outside the program's rules.

## Repository layout

```
program/    Native Rust program (solana-program 2.2), built with cargo build-sbf
client/     TypeScript client + full-loop demo (callpool.ts)
evidence/   Recorded devnet run of the full loop (tx hashes, balances)
```

## Run the demo

Prerequisites: Node ≥ 22.6 (runs the TypeScript client directly), a funded **devnet** keypair.

```bash
# 1. Build & deploy the program (optional — a devnet deployment already exists, see above)
./install-toolchain.sh
export PATH=$PWD/toolchain/cargo/bin:$PWD/toolchain/solana-release/bin:$PATH
cd program && cargo build-sbf && cd ..
solana program deploy program/target/deploy/callpool.so --url devnet \
  --keypair keys/burner-keypair.json --program-id keys/program-keypair.json

# 2. Run the full loop against devnet
cd client && npm install
BURNER_FILE=/path/to/your-devnet-keypair.json node callpool.ts
```

The demo funds two fresh bettors from the creator account, creates a market
("Will SOL be above $100 at market close today?"), places 0.30 / 0.20 / 0.10 SOL bets,
waits for close, resolves, and claims — printing every transaction hash and the
before/after balances, including the expected parimutuel math (winner with 0.30 of a
0.40 winning pool in a 0.60 total pool receives 0.45 gross, 0.441 net of the 2% fee).

A recorded run is in [`evidence/loop-run.txt`](evidence/loop-run.txt).

## Evidence (devnet)

| Step | Transaction |
|---|---|
| Deploy program | [`4Ciu6JHXjfAaPtVrbmS7…`](https://explorer.solana.com/tx/4Ciu6JHXjfAaPtVrbmS7vGZ8VTC6sXEyFW6MkSnTbFnVAeVby7j6NFB8AEryzGZooiY2eM4AezEbouHbdWSL39Gh?cluster=devnet) |
| InitConfig | [`514cUjnDdC3fvynmNxeQ…`](https://explorer.solana.com/tx/514cUjnDdC3fvynmNxeQyM8Ydrzhb4a1RMMkPm4rk6DhBH6urS7YPoHoJCtoitdkQgCJbj1EdiWfimnDzLQ6p1bD?cluster=devnet) |
| Create market | [`CnJ1j3yM8ZtaYQUh2p8i…`](https://explorer.solana.com/tx/CnJ1j3yM8ZtaYQUh2p8iLGDPkYkA6q9GLxMjEpcAhSaER7GR4tQpvcQGthG5SW91ErspfJWxAWCAZ1easy57Bnw?cluster=devnet) |
| Bet 0.30 SOL → Yes (alice) | [`5XTrFZpgGvGRH8N4wsUb…`](https://explorer.solana.com/tx/5XTrFZpgGvGRH8N4wsUbagba3TzWakvBANARJSNybjHA6LCdjaEuHc28zDR12isn6ecaCuRYuRf4c4aVsnG6ZWqj?cluster=devnet) |
| Bet 0.20 SOL → No (bob) | [`4E7a3yK8Y5BMYo8s3TS8…`](https://explorer.solana.com/tx/4E7a3yK8Y5BMYo8s3TS8gac9QCMiDh13apJhPL76vUU5Dm2EpeXN1C3BtE6DTUTMjTRMdeg14B6aoEoRZ59URKY5?cluster=devnet) |
| Bet 0.10 SOL → Yes (creator) | [`4NdsWod9wBVh2DUQXsWv…`](https://explorer.solana.com/tx/4NdsWod9wBVh2DUQXsWvZorEbgQuqzSWb8bsNDj8Ph22no58GRogJW9mNPbTyn2CoVvkjEVGwZjFcT9dAgVekDCG?cluster=devnet) |
| Resolve (Yes wins) | [`U6b2mnUXfZR3wKtJ8pks…`](https://explorer.solana.com/tx/U6b2mnUXfZR3wKtJ8pksibnbeMLdmMx9u3wX1ZkYPLFwWkGM3ND35QrbQKymMCxrTbjuFkQQKjUghVBPLGtBN1p?cluster=devnet) |
| Winner claim — alice (0.441 SOL) | [`pH4onvGhjjuD1G1GGueb…`](https://explorer.solana.com/tx/pH4onvGhjjuD1G1GGuebaDwgLAPxa9Fh2k9Uyr9Ay7nU86mRq2dV99SPGb3UtcRDaP4z5M4VbbXxkVQdZJFNsQ7?cluster=devnet) |
| Winner claim — creator (0.147 SOL) | [`5QxG7AwBFYCPnLPkBWbv…`](https://explorer.solana.com/tx/5QxG7AwBFYCPnLPkBWbvzUWRm13aC4R8oaAituhaJZTf7pHupdEmH8Q1FTcvPnm3TDxie1zLrLSrDByEUzcokCrk?cluster=devnet) |

Full recorded run: [`evidence/loop-run.txt`](evidence/loop-run.txt). Program on Explorer: https://explorer.solana.com/address/7goqdLXkWSCFcTYqNmiqYBQBRmsYskVJJy1Y3etoiqrs?cluster=devnet

## Security notes / limitations

This is a hackathon demo on devnet: the market creator is the oracle (a production version
would plug in a decentralized oracle / dispute window), markets are single-resolution, and
integer division leaves negligible dust in the vault. Funds are devnet SOL and valueless.

## License

MIT — see [LICENSE](LICENSE).
