// Devnet runner for callpool.ts — transport shim ONLY.
// The build sandbox's egress proxy breaks websocket (wss) connections, and
// @solana/web3.js's default confirmTransaction relies on a ws subscription,
// so every confirmation times out even though the transactions land.
// This wrapper patches Connection#confirmTransaction to poll the HTTP RPC
// (getSignatureStatus) instead. It changes NOTHING about the instructions,
// amounts, accounts or flow of callpool.ts — the exact same client code runs.
import { Connection } from "@solana/web3.js";

const RANK = { processed: 0, confirmed: 1, finalized: 2 };
Connection.prototype.confirmTransaction = async function (strategy, commitment) {
  const sig = typeof strategy === "string" ? strategy : strategy.signature;
  const want = RANK[commitment ?? this.commitment ?? "confirmed"] ?? 1;
  const deadline = Date.now() + 120_000;
  for (;;) {
    const st = await this.getSignatureStatus(sig, { searchTransactionHistory: true });
    const s = st?.value;
    if (s) {
      if (s.err) {
        const e = new Error(`Transaction ${sig} failed: ${JSON.stringify(s.err)}`);
        e.signature = sig;
        throw e;
      }
      if ((RANK[s.confirmationStatus] ?? 0) >= want) {
        return { context: st.context, value: { err: null } };
      }
    }
    if (Date.now() > deadline) {
      const e = new Error(`Transaction was not confirmed in 120.00 seconds (HTTP polling). Signature: ${sig}`);
      e.signature = sig;
      throw e;
    }
    await new Promise((r) => setTimeout(r, 1500));
  }
};

await import("./callpool.ts");
