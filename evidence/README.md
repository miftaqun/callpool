# Evidence

- `loop-run.txt` — the recorded full-loop **devnet** run of the TypeScript client
  (create market → bets → resolve → claims, with transaction hashes and balances),
  executed 2026-12-04 against program `7goqdLXkWSCFcTYqNmiqYBQBRmsYskVJJy1Y3etoiqrs`.
  Generated with `cd client && node run-devnet.mjs | tee ../evidence/loop-run.txt`
  (`run-devnet.mjs` runs the unmodified `callpool.ts`; it only swaps web3.js's
  websocket confirmation for equivalent HTTP polling — see the header note inside
  `loop-run.txt`. On an unrestricted network, plain `node callpool.ts` works as-is.)
- `local-loop-run.txt` — the same loop executed locally on LiteSVM (2026-12-03),
  before devnet funding was available; its results are lamport-identical to the
  devnet run.
