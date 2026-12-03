// CallPool — full-loop devnet demo client.
//
// Runs the complete lifecycle against the deployed CallPool program:
//   InitConfig (if needed) -> CreateMarket -> two bettors bet on different
//   outcomes -> wait for close -> Resolve -> winner claims -> balances.
// All byte layouts mirror program/src/lib.rs exactly (hand-rolled, no IDL).
//
// Usage:  node callpool.ts            (Node >= 22.6 runs .ts directly)
// Env:    CALLPOOL_PROGRAM_ID  — deployed program id (or deployments.json)
//         SOLANA_RPC_URL       — default https://api.devnet.solana.com
//         BURNER_FILE          — default ~/workspace/nilly/burner-sol.json

import {
  Connection,
  Keypair,
  LAMPORTS_PER_SOL,
  PublicKey,
  SystemProgram,
  Transaction,
  TransactionInstruction,
} from "@solana/web3.js";
import bs58 from "bs58";
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const RPC = process.env.SOLANA_RPC_URL ?? "https://api.devnet.solana.com";
const conn = new Connection(RPC, "confirmed");

function loadProgramId(): PublicKey {
  if (process.env.CALLPOOL_PROGRAM_ID) return new PublicKey(process.env.CALLPOOL_PROGRAM_ID);
  const dep = JSON.parse(readFileSync(join(import.meta.dirname, "..", "deployments.json"), "utf8"));
  return new PublicKey(dep.programId);
}
const PROGRAM_ID = loadProgramId();

// ---------- keypair loading (never prints secret material) ----------
function keypairFromSecretValue(v: unknown): Keypair {
  if (Array.isArray(v)) return Keypair.fromSecretKey(Uint8Array.from(v as number[]));
  if (typeof v === "string") {
    const s = v.trim();
    if (/^[0-9a-fA-F]{128}$/.test(s)) return Keypair.fromSecretKey(Buffer.from(s, "hex"));
    if (/^[0-9a-fA-F]{64}$/.test(s)) return Keypair.fromSeed(Buffer.from(s, "hex"));
    return Keypair.fromSecretKey(bs58.decode(s));
  }
  throw new Error("unrecognized private_key format in burner file");
}

function loadBurner(): Keypair {
  const path = process.env.BURNER_FILE ?? join(homedir(), "workspace/nilly/burner-sol.json");
  const j = JSON.parse(readFileSync(path, "utf8"));
  const kp = keypairFromSecretValue(j.private_key ?? j.privateKey ?? j.secret_key ?? j.secret_key_bytes);
  if (j.address && j.address !== kp.publicKey.toBase58()) {
    throw new Error("burner file address does not match derived public key");
  }
  return kp;
}

// ---------- byte helpers ----------
const u64le = (v: bigint | number): Buffer => {
  const b = Buffer.alloc(8);
  b.writeBigUInt64LE(BigInt(v));
  return b;
};
const i64le = (v: number): Buffer => {
  const b = Buffer.alloc(8);
  b.writeBigInt64LE(BigInt(v));
  return b;
};
const str = (s: string): Buffer => {
  const bytes = Buffer.from(s, "utf8");
  const len = Buffer.alloc(2);
  len.writeUInt16LE(bytes.length);
  return Buffer.concat([len, bytes]);
};

// ---------- PDA helpers ----------
const pda = (seeds: (Buffer | Uint8Array)[]): PublicKey =>
  PublicKey.findProgramAddressSync(seeds, PROGRAM_ID)[0];
const configPda = () => pda([Buffer.from("config")]);
const feeVaultPda = () => pda([Buffer.from("fees")]);
const marketPda = (creator: PublicKey, id: bigint) =>
  pda([Buffer.from("market"), creator.toBuffer(), u64le(id)]);
const vaultPda = (market: PublicKey) => pda([Buffer.from("vault"), market.toBuffer()]);
const betPda = (market: PublicKey, bettor: PublicKey) =>
  pda([Buffer.from("bet"), market.toBuffer(), bettor.toBuffer()]);

// ---------- tx helper ----------
async function send(
  label: string,
  ix: TransactionInstruction,
  signers: Keypair[],
  payer: Keypair,
): Promise<string> {
  const tx = new Transaction().add(ix);
  const sig = await conn.sendTransaction(tx, signers, { preflightCommitment: "confirmed" });
  await conn.confirmTransaction(sig, "confirmed");
  console.log(`  [${label}] tx ${sig}`);
  console.log(`      explorer: https://explorer.solana.com/tx/${sig}?cluster=devnet`);
  return sig;
}

const sol = (lamports: number | bigint): string =>
  `${(Number(lamports) / LAMPORTS_PER_SOL).toFixed(6)} SOL`;
const bal = async (pk: PublicKey): Promise<number> => conn.getBalance(pk, "confirmed");

// ---------- market account parsing (mirrors Rust layout) ----------
function parseMarket(data: Buffer) {
  const pools: bigint[] = [];
  for (let i = 0; i < 4; i++) pools.push(data.readBigUInt64LE(48 + i * 8));
  const qlen = data.readUInt16LE(96);
  const question = data.subarray(98, 98 + qlen).toString("utf8");
  const n = data[3];
  const labels: string[] = [];
  for (let i = 0; i < n; i++) {
    const off = 298 + i * 42;
    const llen = data.readUInt16LE(off);
    labels.push(data.subarray(off + 2, off + 2 + llen).toString("utf8"));
  }
  return {
    resolved: data[1] === 1,
    winningOutcome: data[2],
    numOutcomes: n,
    cancelled: data[4] === 1,
    creator: new PublicKey(data.subarray(8, 40)).toBase58(),
    totalPool: data.readBigUInt64LE(40),
    pools: pools.slice(0, n),
    closeTime: Number(data.readBigInt64LE(80)),
    resolveDeadline: Number(data.readBigInt64LE(88)),
    question,
    labels,
  };
}

async function main() {
  console.log("=== CallPool full-loop demo (devnet) ===");
  console.log(`RPC: ${RPC}`);
  console.log(`Program: ${PROGRAM_ID.toBase58()}`);

  const creator = loadBurner();
  console.log(`Creator/authority (burner): ${creator.publicKey.toBase58()}`);

  // Fund creator if needed (devnet airdrop only).
  let creatorBal = await bal(creator.publicKey);
  console.log(`Creator balance: ${sol(creatorBal)}`);
  if (creatorBal < 1.5 * LAMPORTS_PER_SOL) {
    console.log("Requesting devnet airdrop (2 SOL)...");
    try {
      const sig = await conn.requestAirdrop(creator.publicKey, 2 * LAMPORTS_PER_SOL);
      await conn.confirmTransaction(sig, "confirmed");
      creatorBal = await bal(creator.publicKey);
      console.log(`Airdrop done: ${sig}; balance now ${sol(creatorBal)}`);
    } catch (e) {
      console.log(`Airdrop failed (${(e as Error).message}); continuing with current balance.`);
    }
  }

  // Two fresh bettors, funded from the creator (devnet SOL, valueless).
  const alice = Keypair.generate();
  const bob = Keypair.generate();
  const fundTx = new Transaction()
    .add(SystemProgram.transfer({ fromPubkey: creator.publicKey, toPubkey: alice.publicKey, lamports: 0.5 * LAMPORTS_PER_SOL }))
    .add(SystemProgram.transfer({ fromPubkey: creator.publicKey, toPubkey: bob.publicKey, lamports: 0.5 * LAMPORTS_PER_SOL }));
  const fundSig = await conn.sendTransaction(fundTx, [creator]);
  await conn.confirmTransaction(fundSig, "confirmed");
  console.log(`Funded bettors: alice ${alice.publicKey.toBase58()}, bob ${bob.publicKey.toBase58()}`);
  console.log(`  [fund] tx ${fundSig}`);

  // --- 1. InitConfig (skip if already initialized) ---
  const config = configPda();
  const feeVault = feeVaultPda();
  const configInfo = await conn.getAccountInfo(config, "confirmed");
  if (!configInfo) {
    const ix = new TransactionInstruction({
      programId: PROGRAM_ID,
      keys: [
        { pubkey: creator.publicKey, isSigner: true, isWritable: true },
        { pubkey: config, isSigner: false, isWritable: true },
        { pubkey: feeVault, isSigner: false, isWritable: true },
        { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      ],
      data: Buffer.from([0]),
    });
    await send("InitConfig", ix, [creator], creator);
  } else {
    console.log("  [InitConfig] already initialized, skipped");
  }

  // --- 2. CreateMarket ---
  const marketId = BigInt(Date.now());
  const now = Math.floor(Date.now() / 1000);
  const closeTime = now + 75; // bets open ~75s
  const resolveDeadline = now + 3600;
  const question = "Will SOL be above $100 at market close today?";
  const labels = ["Yes", "No"];
  const market = marketPda(creator.publicKey, marketId);
  const vault = vaultPda(market);
  const createData = Buffer.concat([
    Buffer.from([1]),
    u64le(marketId),
    i64le(closeTime),
    i64le(resolveDeadline),
    Buffer.from([labels.length]),
    str(question),
    ...labels.map(str),
  ]);
  await send(
    "CreateMarket",
    new TransactionInstruction({
      programId: PROGRAM_ID,
      keys: [
        { pubkey: creator.publicKey, isSigner: true, isWritable: true },
        { pubkey: market, isSigner: false, isWritable: true },
        { pubkey: vault, isSigner: false, isWritable: true },
        { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      ],
      data: createData,
    }),
    [creator],
    creator,
  );
  let mInfo = await conn.getAccountInfo(market, "confirmed");
  let m = parseMarket(mInfo!.data as Buffer);
  console.log(`  Market ${market.toBase58()}: "${m.question}" outcomes=${m.labels.join("/")} close=${new Date(m.closeTime * 1000).toISOString()}`);

  // --- 3. Bets: alice 0.30 SOL on Yes(0), bob 0.20 SOL on No(1), creator 0.10 on Yes(0) ---
  const placeBet = async (bettor: Keypair, outcome: number, amount: number, label: string) => {
    const ix = new TransactionInstruction({
      programId: PROGRAM_ID,
      keys: [
        { pubkey: bettor.publicKey, isSigner: true, isWritable: true },
        { pubkey: market, isSigner: false, isWritable: true },
        { pubkey: vault, isSigner: false, isWritable: true },
        { pubkey: betPda(market, bettor.publicKey), isSigner: false, isWritable: true },
        { pubkey: SystemProgram.programId, isSigner: false, isWritable: false },
      ],
      data: Buffer.concat([Buffer.from([2, outcome]), u64le(amount)]),
    });
    await send(label, ix, [bettor], bettor);
  };
  const betA = 0.30 * LAMPORTS_PER_SOL;
  const betB = 0.20 * LAMPORTS_PER_SOL;
  const betC = 0.10 * LAMPORTS_PER_SOL;
  await placeBet(alice, 0, betA, "Bet alice 0.30 SOL -> Yes");
  await placeBet(bob, 1, betB, "Bet bob 0.20 SOL -> No");
  await placeBet(creator, 0, betC, "Bet creator 0.10 SOL -> Yes");

  mInfo = await conn.getAccountInfo(market, "confirmed");
  m = parseMarket(mInfo!.data as Buffer);
  const vaultBal = await bal(vault);
  console.log(`  Pools after bets: Yes=${sol(m.pools[0])} No=${sol(m.pools[1])} total=${sol(m.totalPool)}; vault balance=${sol(vaultBal)}`);

  const before = {
    alice: await bal(alice.publicKey),
    bob: await bal(bob.publicKey),
    creator: await bal(creator.publicKey),
  };
  console.log(`  Balances before resolve/claim: alice=${sol(before.alice)} bob=${sol(before.bob)} creator=${sol(before.creator)}`);

  // --- 4. Wait for close, then Resolve(Yes) by creator ---
  const waitSec = m.closeTime - Math.floor(Date.now() / 1000) + 2;
  console.log(`  Waiting ${waitSec}s for betting to close...`);
  await new Promise((r) => setTimeout(r, Math.max(waitSec, 1) * 1000));
  await send(
    "Resolve(Yes)",
    new TransactionInstruction({
      programId: PROGRAM_ID,
      keys: [
        { pubkey: creator.publicKey, isSigner: true, isWritable: false },
        { pubkey: market, isSigner: false, isWritable: true },
      ],
      data: Buffer.from([3, 0]),
    }),
    [creator],
    creator,
  );
  mInfo = await conn.getAccountInfo(market, "confirmed");
  m = parseMarket(mInfo!.data as Buffer);
  console.log(`  Market resolved=${m.resolved} winningOutcome=${m.winningOutcome}`);

  // --- 5. Claims ---
  const claim = async (bettor: Keypair, label: string): Promise<string | null> => {
    const ix = new TransactionInstruction({
      programId: PROGRAM_ID,
      keys: [
        { pubkey: bettor.publicKey, isSigner: true, isWritable: true },
        { pubkey: market, isSigner: false, isWritable: false },
        { pubkey: vault, isSigner: false, isWritable: true },
        { pubkey: betPda(market, bettor.publicKey), isSigner: false, isWritable: true },
        { pubkey: feeVault, isSigner: false, isWritable: true },
      ],
      data: Buffer.from([5]),
    });
    try {
      return await send(label, ix, [bettor], bettor);
    } catch (e) {
      console.log(`  [${label}] FAILED as expected: ${(e as Error).message.split("\n")[0]}`);
      return null;
    }
  };
  await claim(alice, "Claim alice (winner)");
  await claim(creator, "Claim creator (winner)");
  await claim(bob, "Claim bob (loser, must fail)");

  // --- 6. Final state ---
  const after = {
    alice: await bal(alice.publicKey),
    bob: await bal(bob.publicKey),
    creator: await bal(creator.publicKey),
  };
  const feeBal = await bal(feeVault);
  const vaultAfter = await bal(vault);
  console.log("=== Final ===");
  console.log(`  alice:   ${sol(before.alice)} -> ${sol(after.alice)} (delta ${sol(after.alice - before.alice)})`);
  console.log(`  bob:     ${sol(before.bob)} -> ${sol(after.bob)} (delta ${sol(after.bob - before.bob)})`);
  console.log(`  creator: ${sol(before.creator)} -> ${sol(after.creator)} (delta ${sol(after.creator - before.creator)})`);
  console.log(`  fee vault balance: ${sol(feeBal)} (2% protocol fees accumulate here)`);
  console.log(`  market vault remaining: ${sol(vaultAfter)} (rent-exempt reserve)`);
  // Expected: total 0.60, winning pool 0.40. alice gross 0.45 fee 0.009 net 0.441;
  // creator gross 0.15 fee 0.003 net 0.147 (both minus their claim tx fees).
  console.log("  Expected net payouts: alice 0.441 SOL, creator 0.147 SOL, fees 0.012 SOL total.");
  console.log("=== Loop complete ===");
}

main().catch((e) => {
  console.error("FATAL:", e);
  process.exit(1);
});
