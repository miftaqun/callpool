//! CallPool — a parimutuel prediction market program for Solana (devnet demo).
//!
//! Native Rust on solana-program (no Anchor). Hand-rolled byte layouts,
//! mirrored exactly by the TypeScript client.
//!
//! Accounts:
//! - Config   PDA ["config"]                        — protocol authority + fee params
//! - FeeVault PDA ["fees"]                          — accumulates the 2% protocol fee
//! - Market   PDA ["market", creator, market_id]    — one prediction market
//! - Vault    PDA ["vault", market]                 — program-owned SOL pool for a market
//! - Bet      PDA ["bet", market, bettor]           — one bettor's positions in a market
//!
//! Instructions (first byte = tag):
//! 0 InitConfig   — create Config + FeeVault (once)
//! 1 CreateMarket — u64 market_id, i64 close_time, i64 resolve_deadline,
//!                  u8 num_outcomes, str question, str labels[num_outcomes]
//! 2 PlaceBet     — u8 outcome, u64 amount_lamports
//! 3 Resolve      — u8 winning_outcome (creator only, after close)
//! 4 Cancel       — anyone, after resolve_deadline if unresolved (full refunds)
//! 5 Claim        — winner payout (parimutuel, minus 2% fee) or refund if cancelled
//! 6 ClaimFees    — authority withdraws accumulated fees

use solana_program::{
    account_info::{next_account_info, AccountInfo},
    clock::Clock,
    entrypoint,
    entrypoint::ProgramResult,
    msg,
    program::{invoke, invoke_signed},
    program_error::ProgramError,
    pubkey::Pubkey,
    rent::Rent,
    system_instruction,
    sysvar::Sysvar,
};

pub const FEE_BPS: u64 = 200; // 2%
pub const MAX_OUTCOMES: usize = 4;
pub const MARKET_SPACE: usize = 1024;
pub const BET_SPACE: usize = 128;
pub const CONFIG_SPACE: usize = 64;

// ---------- errors ----------
pub const ERR_INVALID_STATE: u32 = 1;
pub const ERR_UNAUTHORIZED: u32 = 2;
pub const ERR_BAD_OUTCOME: u32 = 3;
pub const ERR_TOO_EARLY: u32 = 4;
pub const ERR_MARKET_CLOSED: u32 = 5;
pub const ERR_NOTHING_TO_CLAIM: u32 = 6;
pub const ERR_ALREADY_CLAIMED: u32 = 7;
pub const ERR_BAD_PARAMS: u32 = 8;

fn err(code: u32) -> ProgramError {
    ProgramError::Custom(code)
}

// ---------- little-endian helpers ----------
fn rd_u16(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(d[o..o + 2].try_into().unwrap())
}
fn rd_u64(d: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}
fn rd_i64(d: &[u8], o: usize) -> i64 {
    i64::from_le_bytes(d[o..o + 8].try_into().unwrap())
}
fn wr_u16(d: &mut [u8], o: usize, v: u16) {
    d[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn wr_u64(d: &mut [u8], o: usize, v: u64) {
    d[o..o + 8].copy_from_slice(&v.to_le_bytes());
}
fn wr_i64(d: &mut [u8], o: usize, v: i64) {
    d[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

// ---------- Market layout (MARKET_SPACE bytes) ----------
// 0: version u8 | 1: resolved u8 | 2: winning_outcome u8 (255=none) | 3: num_outcomes u8
// 4: cancelled u8 | 5: bump u8 | 6: vault_bump u8 | 7: reserved
// 8..40: creator | 40..48: total_pool | 48..80: pools[4] u64
// 80..88: close_time | 88..96: resolve_deadline
// 96..98: question len u16 | 98..298: question bytes (max 200)
// 298..: 4 label slots, each u16 len + 40 bytes (max 40 each)
const M_QUESTION_MAX: usize = 200;
const M_LABEL_OFF: usize = 298;
const M_LABEL_MAX: usize = 40;
const M_LABEL_SLOT: usize = 2 + M_LABEL_MAX;

struct Market {
    resolved: bool,
    winning_outcome: u8,
    num_outcomes: u8,
    cancelled: bool,
    bump: u8,
    vault_bump: u8,
    creator: Pubkey,
    total_pool: u64,
    pools: [u64; MAX_OUTCOMES],
    close_time: i64,
    resolve_deadline: i64,
}

fn market_load(data: &[u8]) -> Result<Market, ProgramError> {
    if data.len() < MARKET_SPACE || data[0] != 1 {
        return Err(err(ERR_INVALID_STATE));
    }
    let mut pools = [0u64; MAX_OUTCOMES];
    for i in 0..MAX_OUTCOMES {
        pools[i] = rd_u64(data, 48 + i * 8);
    }
    Ok(Market {
        resolved: data[1] == 1,
        winning_outcome: data[2],
        num_outcomes: data[3],
        cancelled: data[4] == 1,
        bump: data[5],
        vault_bump: data[6],
        creator: Pubkey::new_from_array(data[8..40].try_into().unwrap()),
        total_pool: rd_u64(data, 40),
        pools,
        close_time: rd_i64(data, 80),
        resolve_deadline: rd_i64(data, 88),
    })
}

fn market_store(data: &mut [u8], m: &Market) {
    data[1] = m.resolved as u8;
    data[2] = m.winning_outcome;
    data[3] = m.num_outcomes;
    data[4] = m.cancelled as u8;
    data[5] = m.bump;
    data[6] = m.vault_bump;
    data[8..40].copy_from_slice(m.creator.as_ref());
    wr_u64(data, 40, m.total_pool);
    for i in 0..MAX_OUTCOMES {
        wr_u64(data, 48 + i * 8, m.pools[i]);
    }
    wr_i64(data, 80, m.close_time);
    wr_i64(data, 88, m.resolve_deadline);
}

// ---------- Bet layout (BET_SPACE bytes) ----------
// 0: version | 1: claimed u8 | 2: bump | 3: reserved
// 4..36: bettor | 36..68: market | 68..100: amounts[4] u64
struct Bet {
    claimed: bool,
    bump: u8,
    bettor: Pubkey,
    market: Pubkey,
    amounts: [u64; MAX_OUTCOMES],
}

fn bet_load(data: &[u8]) -> Result<Bet, ProgramError> {
    if data.len() < BET_SPACE || data[0] != 1 {
        return Err(err(ERR_INVALID_STATE));
    }
    let mut amounts = [0u64; MAX_OUTCOMES];
    for i in 0..MAX_OUTCOMES {
        amounts[i] = rd_u64(data, 68 + i * 8);
    }
    Ok(Bet {
        claimed: data[1] == 1,
        bump: data[2],
        bettor: Pubkey::new_from_array(data[4..36].try_into().unwrap()),
        market: Pubkey::new_from_array(data[36..68].try_into().unwrap()),
        amounts,
    })
}

fn bet_store(data: &mut [u8], b: &Bet) {
    data[0] = 1;
    data[1] = b.claimed as u8;
    data[2] = b.bump;
    data[4..36].copy_from_slice(b.bettor.as_ref());
    data[36..68].copy_from_slice(b.market.as_ref());
    for i in 0..MAX_OUTCOMES {
        wr_u64(data, 68 + i * 8, b.amounts[i]);
    }
}

// ---------- Config layout (CONFIG_SPACE bytes) ----------
// 0: version | 1: bump | 2: fee_vault_bump | 3..5: fee_bps u16 | 8..40: authority

entrypoint!(process_instruction);

pub fn process_instruction(
    program_id: &Pubkey,
    accounts: &[AccountInfo],
    data: &[u8],
) -> ProgramResult {
    if data.is_empty() {
        return Err(ProgramError::InvalidInstructionData);
    }
    match data[0] {
        0 => init_config(program_id, accounts),
        1 => create_market(program_id, accounts, &data[1..]),
        2 => place_bet(program_id, accounts, &data[1..]),
        3 => resolve(program_id, accounts, &data[1..]),
        4 => cancel(program_id, accounts),
        5 => claim(program_id, accounts),
        6 => claim_fees(program_id, accounts),
        _ => Err(ProgramError::InvalidInstructionData),
    }
}

fn create_pda<'a>(
    payer: &AccountInfo<'a>,
    pda: &AccountInfo<'a>,
    system: &AccountInfo<'a>,
    space: usize,
    owner: &Pubkey,
    seeds: &[&[u8]],
    signer_seeds: &[&[&[u8]]],
) -> ProgramResult {
    let rent = Rent::get()?;
    let lamports = rent.minimum_balance(space);
    let ix = system_instruction::create_account(payer.key, pda.key, lamports, space as u64, owner);
    let _ = seeds;
    invoke_signed(&ix, &[payer.clone(), pda.clone(), system.clone()], signer_seeds)
}

fn init_config(program_id: &Pubkey, accounts: &[AccountInfo]) -> ProgramResult {
    let it = &mut accounts.iter();
    let authority = next_account_info(it)?;
    let config = next_account_info(it)?;
    let fee_vault = next_account_info(it)?;
    let system = next_account_info(it)?;
    if !authority.is_signer {
        return Err(err(ERR_UNAUTHORIZED));
    }
    let (config_key, bump) = Pubkey::find_program_address(&[b"config"], program_id);
    if config_key != *config.key {
        return Err(err(ERR_INVALID_STATE));
    }
    let (fees_key, fv_bump) = Pubkey::find_program_address(&[b"fees"], program_id);
    if fees_key != *fee_vault.key {
        return Err(err(ERR_INVALID_STATE));
    }
    create_pda(authority, config, system, CONFIG_SPACE, program_id, &[], &[&[b"config", &[bump]]])?;
    create_pda(authority, fee_vault, system, 0, program_id, &[], &[&[b"fees", &[fv_bump]]])?;
    let mut d = config.try_borrow_mut_data()?;
    d[0] = 1;
    d[1] = bump;
    d[2] = fv_bump;
    wr_u16(&mut d, 3, FEE_BPS as u16);
    d[8..40].copy_from_slice(authority.key.as_ref());
    msg!("CallPool config initialized; fee {} bps", FEE_BPS);
    Ok(())
}

/// Parse a u16-length-prefixed string starting at `off`; returns (text bytes, next off).
fn parse_str<'a>(data: &'a [u8], off: usize) -> Result<(&'a [u8], usize), ProgramError> {
    if data.len() < off + 2 {
        return Err(ProgramError::InvalidInstructionData);
    }
    let len = rd_u16(data, off) as usize;
    if data.len() < off + 2 + len {
        return Err(ProgramError::InvalidInstructionData);
    }
    Ok((&data[off + 2..off + 2 + len], off + 2 + len))
}

fn create_market(program_id: &Pubkey, accounts: &[AccountInfo], data: &[u8]) -> ProgramResult {
    // args: u64 market_id, i64 close_time, i64 resolve_deadline, u8 num_outcomes, str question, str labels[]
    if data.len() < 25 {
        return Err(ProgramError::InvalidInstructionData);
    }
    let market_id = rd_u64(data, 0);
    let close_time = rd_i64(data, 8);
    let resolve_deadline = rd_i64(data, 16);
    let num_outcomes = data[24];
    if !(2..=MAX_OUTCOMES as u8).contains(&num_outcomes) {
        return Err(err(ERR_BAD_PARAMS));
    }
    let (question, mut off) = parse_str(data, 25)?;
    if question.len() > M_QUESTION_MAX {
        return Err(err(ERR_BAD_PARAMS));
    }
    let mut labels: Vec<&[u8]> = Vec::new();
    for _ in 0..num_outcomes {
        let (label, next) = parse_str(data, off)?;
        if label.len() > M_LABEL_MAX {
            return Err(err(ERR_BAD_PARAMS));
        }
        labels.push(label);
        off = next;
    }
    let now = Clock::get()?.unix_timestamp;
    if close_time <= now || resolve_deadline <= close_time {
        return Err(err(ERR_BAD_PARAMS));
    }

    let it = &mut accounts.iter();
    let creator = next_account_info(it)?;
    let market_ai = next_account_info(it)?;
    let vault = next_account_info(it)?;
    let system = next_account_info(it)?;
    if !creator.is_signer {
        return Err(err(ERR_UNAUTHORIZED));
    }
    let id_bytes = market_id.to_le_bytes();
    let (market_key, bump) = Pubkey::find_program_address(
        &[b"market", creator.key.as_ref(), &id_bytes],
        program_id,
    );
    if market_key != *market_ai.key {
        return Err(err(ERR_INVALID_STATE));
    }
    let (vault_key, vault_bump) =
        Pubkey::find_program_address(&[b"vault", market_ai.key.as_ref()], program_id);
    if vault_key != *vault.key {
        return Err(err(ERR_INVALID_STATE));
    }
    create_pda(
        creator,
        market_ai,
        system,
        MARKET_SPACE,
        program_id,
        &[],
        &[&[b"market", creator.key.as_ref(), &id_bytes, &[bump]]],
    )?;
    create_pda(
        creator,
        vault,
        system,
        0,
        program_id,
        &[],
        &[&[b"vault", market_ai.key.as_ref(), &[vault_bump]]],
    )?;

    let m = Market {
        resolved: false,
        winning_outcome: 255,
        num_outcomes,
        cancelled: false,
        bump,
        vault_bump,
        creator: *creator.key,
        total_pool: 0,
        pools: [0; MAX_OUTCOMES],
        close_time,
        resolve_deadline,
    };
    let mut d = market_ai.try_borrow_mut_data()?;
    d[0] = 1;
    market_store(&mut d, &m);
    wr_u16(&mut d, 96, question.len() as u16);
    d[98..98 + question.len()].copy_from_slice(question);
    for (i, label) in labels.iter().enumerate() {
        let slot = M_LABEL_OFF + i * M_LABEL_SLOT;
        wr_u16(&mut d, slot, label.len() as u16);
        d[slot + 2..slot + 2 + label.len()].copy_from_slice(label);
    }
    msg!("Market created: {}", market_ai.key);
    Ok(())
}

fn place_bet(program_id: &Pubkey, accounts: &[AccountInfo], data: &[u8]) -> ProgramResult {
    // args: u8 outcome, u64 amount
    if data.len() < 9 {
        return Err(ProgramError::InvalidInstructionData);
    }
    let outcome = data[0] as usize;
    let amount = rd_u64(data, 1);
    if amount == 0 {
        return Err(err(ERR_BAD_PARAMS));
    }
    let it = &mut accounts.iter();
    let bettor = next_account_info(it)?;
    let market_ai = next_account_info(it)?;
    let vault = next_account_info(it)?;
    let bet_ai = next_account_info(it)?;
    let system = next_account_info(it)?;
    if !bettor.is_signer {
        return Err(err(ERR_UNAUTHORIZED));
    }
    if market_ai.owner != program_id || vault.owner != program_id {
        return Err(err(ERR_INVALID_STATE));
    }
    let (vault_key, _) = Pubkey::find_program_address(&[b"vault", market_ai.key.as_ref()], program_id);
    if vault_key != *vault.key {
        return Err(err(ERR_INVALID_STATE));
    }
    let (bet_key, bet_bump) = Pubkey::find_program_address(
        &[b"bet", market_ai.key.as_ref(), bettor.key.as_ref()],
        program_id,
    );
    if bet_key != *bet_ai.key {
        return Err(err(ERR_INVALID_STATE));
    }

    let now = Clock::get()?.unix_timestamp;
    let mut m = market_load(&market_ai.try_borrow_data()?)?;
    if m.resolved || m.cancelled {
        return Err(err(ERR_INVALID_STATE));
    }
    if now >= m.close_time {
        return Err(err(ERR_MARKET_CLOSED));
    }
    if outcome >= m.num_outcomes as usize {
        return Err(err(ERR_BAD_OUTCOME));
    }

    // Create the bet account on first use.
    if bet_ai.owner == &solana_program::system_program::ID && bet_ai.lamports() == 0 {
        create_pda(
            bettor,
            bet_ai,
            system,
            BET_SPACE,
            program_id,
            &[],
            &[&[b"bet", market_ai.key.as_ref(), bettor.key.as_ref(), &[bet_bump]]],
        )?;
        let fresh = Bet {
            claimed: false,
            bump: bet_bump,
            bettor: *bettor.key,
            market: *market_ai.key,
            amounts: [0; MAX_OUTCOMES],
        };
        bet_store(&mut bet_ai.try_borrow_mut_data()?, &fresh);
    }

    // Move SOL bettor -> vault.
    let ix = system_instruction::transfer(bettor.key, vault.key, amount);
    invoke(&ix, &[bettor.clone(), vault.clone(), system.clone()])?;

    let mut b = bet_load(&bet_ai.try_borrow_data()?)?;
    if b.bettor != *bettor.key || b.market != *market_ai.key || b.claimed {
        return Err(err(ERR_INVALID_STATE));
    }
    b.amounts[outcome] = b.amounts[outcome].checked_add(amount).ok_or(err(ERR_BAD_PARAMS))?;
    bet_store(&mut bet_ai.try_borrow_mut_data()?, &b);

    m.pools[outcome] = m.pools[outcome].checked_add(amount).ok_or(err(ERR_BAD_PARAMS))?;
    m.total_pool = m.total_pool.checked_add(amount).ok_or(err(ERR_BAD_PARAMS))?;
    market_store(&mut market_ai.try_borrow_mut_data()?, &m);
    msg!("Bet {} lamports on outcome {}", amount, outcome);
    Ok(())
}

fn resolve(program_id: &Pubkey, accounts: &[AccountInfo], data: &[u8]) -> ProgramResult {
    if data.is_empty() {
        return Err(ProgramError::InvalidInstructionData);
    }
    let winning = data[0];
    let it = &mut accounts.iter();
    let creator = next_account_info(it)?;
    let market_ai = next_account_info(it)?;
    if market_ai.owner != program_id {
        return Err(err(ERR_INVALID_STATE));
    }
    let mut m = market_load(&market_ai.try_borrow_data()?)?;
    if *creator.key != m.creator || !creator.is_signer {
        return Err(err(ERR_UNAUTHORIZED));
    }
    if m.resolved || m.cancelled {
        return Err(err(ERR_INVALID_STATE));
    }
    let now = Clock::get()?.unix_timestamp;
    if now < m.close_time {
        return Err(err(ERR_TOO_EARLY));
    }
    if winning >= m.num_outcomes {
        return Err(err(ERR_BAD_OUTCOME));
    }
    m.resolved = true;
    m.winning_outcome = winning;
    market_store(&mut market_ai.try_borrow_mut_data()?, &m);
    msg!("Market resolved: outcome {} wins", winning);
    Ok(())
}

fn cancel(program_id: &Pubkey, accounts: &[AccountInfo]) -> ProgramResult {
    let it = &mut accounts.iter();
    let _caller = next_account_info(it)?;
    let market_ai = next_account_info(it)?;
    if market_ai.owner != program_id {
        return Err(err(ERR_INVALID_STATE));
    }
    let mut m = market_load(&market_ai.try_borrow_data()?)?;
    if m.resolved || m.cancelled {
        return Err(err(ERR_INVALID_STATE));
    }
    let now = Clock::get()?.unix_timestamp;
    if now <= m.resolve_deadline {
        return Err(err(ERR_TOO_EARLY));
    }
    m.cancelled = true;
    market_store(&mut market_ai.try_borrow_mut_data()?, &m);
    msg!("Market cancelled; refunds open");
    Ok(())
}

/// Move lamports out of a program-owned account into another account.
fn debit_credit(from: &AccountInfo, to: &AccountInfo, amount: u64) -> ProgramResult {
    **from.try_borrow_mut_lamports()? = from
        .lamports()
        .checked_sub(amount)
        .ok_or(ProgramError::InsufficientFunds)?;
    **to.try_borrow_mut_lamports()? = to
        .lamports()
        .checked_add(amount)
        .ok_or(ProgramError::InsufficientFunds)?;
    Ok(())
}

fn claim(program_id: &Pubkey, accounts: &[AccountInfo]) -> ProgramResult {
    let it = &mut accounts.iter();
    let bettor = next_account_info(it)?;
    let market_ai = next_account_info(it)?;
    let vault = next_account_info(it)?;
    let bet_ai = next_account_info(it)?;
    let fee_vault = next_account_info(it)?;
    if market_ai.owner != program_id || vault.owner != program_id || fee_vault.owner != program_id {
        return Err(err(ERR_INVALID_STATE));
    }
    let (vault_key, _) = Pubkey::find_program_address(&[b"vault", market_ai.key.as_ref()], program_id);
    if vault_key != *vault.key {
        return Err(err(ERR_INVALID_STATE));
    }
    let (fees_key, _) = Pubkey::find_program_address(&[b"fees"], program_id);
    if fees_key != *fee_vault.key {
        return Err(err(ERR_INVALID_STATE));
    }
    let m = market_load(&market_ai.try_borrow_data()?)?;
    let mut b = bet_load(&bet_ai.try_borrow_data()?)?;
    if b.bettor != *bettor.key || b.market != *market_ai.key {
        return Err(err(ERR_UNAUTHORIZED));
    }
    if b.claimed {
        return Err(err(ERR_ALREADY_CLAIMED));
    }

    let (payout, fee) = if m.cancelled {
        let refund: u64 = b.amounts.iter().sum();
        if refund == 0 {
            return Err(err(ERR_NOTHING_TO_CLAIM));
        }
        (refund, 0)
    } else if m.resolved {
        let win = m.winning_outcome as usize;
        let stake = b.amounts[win];
        if stake == 0 || m.pools[win] == 0 {
            return Err(err(ERR_NOTHING_TO_CLAIM));
        }
        let gross = (stake as u128 * m.total_pool as u128 / m.pools[win] as u128) as u64;
        let fee = gross * FEE_BPS / 10_000;
        (gross - fee, fee)
    } else {
        return Err(err(ERR_INVALID_STATE));
    };

    if fee > 0 {
        debit_credit(vault, fee_vault, fee)?;
    }
    if payout > 0 {
        debit_credit(vault, bettor, payout)?;
    }
    b.claimed = true;
    bet_store(&mut bet_ai.try_borrow_mut_data()?, &b);
    msg!("Claimed {} lamports (fee {})", payout, fee);
    Ok(())
}

fn claim_fees(program_id: &Pubkey, accounts: &[AccountInfo]) -> ProgramResult {
    let it = &mut accounts.iter();
    let authority = next_account_info(it)?;
    let config = next_account_info(it)?;
    let fee_vault = next_account_info(it)?;
    if config.owner != program_id || fee_vault.owner != program_id {
        return Err(err(ERR_INVALID_STATE));
    }
    let (config_key, _) = Pubkey::find_program_address(&[b"config"], program_id);
    if config_key != *config.key {
        return Err(err(ERR_INVALID_STATE));
    }
    let (fees_key, _) = Pubkey::find_program_address(&[b"fees"], program_id);
    if fees_key != *fee_vault.key {
        return Err(err(ERR_INVALID_STATE));
    }
    let cd = config.try_borrow_data()?;
    if cd.len() < CONFIG_SPACE || cd[0] != 1 {
        return Err(err(ERR_INVALID_STATE));
    }
    let stored_authority = Pubkey::new_from_array(cd[8..40].try_into().unwrap());
    drop(cd);
    if stored_authority != *authority.key || !authority.is_signer {
        return Err(err(ERR_UNAUTHORIZED));
    }
    let rent_min = Rent::get()?.minimum_balance(0);
    let available = fee_vault.lamports().saturating_sub(rent_min);
    if available == 0 {
        return Err(err(ERR_NOTHING_TO_CLAIM));
    }
    debit_credit(fee_vault, authority, available)?;
    msg!("Fees claimed: {} lamports", available);
    Ok(())
}
