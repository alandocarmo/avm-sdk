#![forbid(unsafe_code)]

//! One contract, sender and target at once.
//!
//! - `probe.spawn` (owner key): an internal deploy of this same code, in this
//!   DApp, carrying `TARGET_SHELL`. Body: salt byte.
//! - `probe.poke` (owner key): sends `probe.touch` to an account, with a
//!   callback. Body: dapp id 32 | account id 32 | SHELL value u128. The
//!   message proposes a FUEL reserve of `RESERVE_SHELLS`.
//! - `probe.touch` (internal): counts the touch.
//! - `probe.result` (callback): records the status and the SHELL returned.
//!
//! Data: "FRZ1" | owner key 32 | package, WASM and descriptor hashes 96 |
//! selection 32 | last status u32 | SHELL returned u128 | callbacks u8 |
//! pokes u8 | touches u8.

use avm_contract_sdk::crypto::blake3;
use avm_contract_sdk::set_owner_key;
use avm_contract_sdk::AccountAddress;
use avm_contract_sdk::CallbackIntent;
use avm_contract_sdk::Caller;
use avm_contract_sdk::CanonicalMessage;
use avm_contract_sdk::Contract;
use avm_contract_sdk::CurrencyAmount;
use avm_contract_sdk::MessageInput;
use avm_contract_sdk::MessageOutput;
use avm_contract_sdk::OutboundIntent;
use avm_contract_sdk::StateUpdate;
use avm_contract_sdk::OWNER_KEY_BYTES;

pub mod generated {
    include!(env!("AVM_CONTRACT_BINDINGS"));
}

const SHELL_CURRENCY_ID: u32 = 2;
/// What a target gets at its deploy: little, so its rent soon exceeds it.
const TARGET_SHELL: u128 = 10_000_000;
/// The FUEL reserve every `probe.touch` proposes: 1000 SHELL, far above the
/// 3,000,000 FUEL (3 SHELL) rejection fee of a frozen account.
const RESERVE_SHELLS: u128 = 1000;
const MAGIC: &[u8; 4] = b"FRZ1";
// Matches `owner_key_offset` in avm-contract.toml.
const OWNER_KEY_OFFSET: usize = 4;
const TEMPLATE: usize = OWNER_KEY_OFFSET + OWNER_KEY_BYTES;
const SELECTION: usize = TEMPLATE + 96;
const STATUS: usize = SELECTION + 32;
const RETURNED: usize = STATUS + 4;
const CALLBACKS: usize = RETURNED + 16;
const POKES: usize = CALLBACKS + 1;
const TOUCHES: usize = POKES + 1;
const DATA_BYTES: usize = TOUCHES + 1;
const ENVELOPE_HEADER_BYTES: usize = 288;

struct FrozenLocalProbe;

fn shells(amount: u128) -> Vec<CurrencyAmount> {
    if amount == 0 {
        return vec![];
    }
    vec![CurrencyAmount {
        currency_id: SHELL_CURRENCY_ID,
        amount,
    }]
}

/// The internal deploy of this code with this owner, a one-byte salt and
/// constructor data 00: its envelope and its account id.
fn deploy_of(state: &[u8], salt: u8) -> (Vec<u8>, [u8; 32]) {
    let owner = &state[OWNER_KEY_OFFSET..TEMPLATE];
    let template = &state[TEMPLATE..SELECTION];
    let init_hash = blake3(&[0]);
    let mut envelope = vec![0; ENVELOPE_HEADER_BYTES];
    envelope[..4].copy_from_slice(b"ACDP");
    envelope[8..40].copy_from_slice(&state[SELECTION..STATUS]);
    envelope[40..136].copy_from_slice(template);
    envelope[136..168].copy_from_slice(owner);
    envelope[168..200].copy_from_slice(&init_hash);
    envelope[266..268].copy_from_slice(&1u16.to_le_bytes());
    envelope[268..272].copy_from_slice(&1u32.to_le_bytes());
    envelope.push(salt);
    envelope.push(0);
    // blake3("AVM_ACCOUNT_ID" | u16 0 | package | owner | u16 salt length |
    // salt | blake3(constructor data)).
    let mut preimage = b"AVM_ACCOUNT_ID".to_vec();
    preimage.extend_from_slice(&[0, 0]);
    preimage.extend_from_slice(&template[..32]);
    preimage.extend_from_slice(owner);
    preimage.extend_from_slice(&1u16.to_le_bytes());
    preimage.push(salt);
    preimage.extend_from_slice(&init_hash);
    (envelope, blake3(&preimage))
}

fn with_callback(mut out: MessageOutput, intent: OutboundIntent) -> MessageOutput {
    out.outbound_intents.push(intent);
    out.callback_intents.push(CallbackIntent {
        outbound_index: 0,
        handler_method_id: generated::methods::PROBE_RESULT,
    });
    out
}

impl Contract for FrozenLocalProbe {
    fn init(input: MessageInput<'_>) -> MessageOutput {
        let Ok(deploy) = input.deploy() else {
            return MessageOutput::failure(generated::errors::INVALID_CALL);
        };
        if deploy.init_data() != [0] {
            return MessageOutput::failure(generated::errors::INVALID_CALL);
        }
        let body = input.message.body();
        if body.len() < ENVELOPE_HEADER_BYTES || &body[..4] != b"ACDP" {
            return MessageOutput::failure(generated::errors::INVALID_CALL);
        }
        let mut data = vec![0; DATA_BYTES];
        data[..4].copy_from_slice(MAGIC);
        if set_owner_key(&mut data, OWNER_KEY_OFFSET as u32, deploy.owner_id()).is_err() {
            return MessageOutput::failure(generated::errors::INVALID_CALL);
        }
        data[TEMPLATE..SELECTION].copy_from_slice(&body[40..136]);
        data[SELECTION..STATUS].copy_from_slice(&input.selected_code_id);
        MessageOutput::success(StateUpdate::FullReplace(data))
    }

    fn process_message(input: MessageInput<'_>) -> MessageOutput {
        if input.state.len() != DATA_BYTES || &input.state[..4] != MAGIC {
            return MessageOutput::failure(generated::errors::INVALID_CALL);
        }
        let mut data = input.state.to_vec();
        if input.message.is_callback() {
            let CanonicalMessage::Internal(message) = input.message else {
                return MessageOutput::failure(generated::errors::INVALID_CALL);
            };
            let Some(header) = message.callback else {
                return MessageOutput::failure(generated::errors::INVALID_CALL);
            };
            let returned: u128 = input
                .message
                .extra()
                .iter()
                .filter(|c| c.currency_id == SHELL_CURRENCY_ID)
                .map(|c| c.amount)
                .sum();
            data[STATUS..RETURNED].copy_from_slice(&header.status_code.to_le_bytes());
            data[RETURNED..CALLBACKS].copy_from_slice(&returned.to_le_bytes());
            data[CALLBACKS] = data[CALLBACKS].wrapping_add(1);
            return MessageOutput::success(StateUpdate::FullReplace(data));
        }
        match (input.caller, input.message.method_id()) {
            (Caller::External(_), generated::methods::PROBE_SPAWN) => {
                let [salt] = input.message.body() else {
                    return MessageOutput::failure(generated::errors::INVALID_CALL);
                };
                let (envelope, account_id) = deploy_of(input.state, *salt);
                let out = MessageOutput::success(StateUpdate::FullReplace(data));
                with_callback(
                    out,
                    OutboundIntent {
                        input_index: 0,
                        destination: AccountAddress {
                            dapp_id: input.destination.dapp_id,
                            account_id,
                        },
                        fuel_fee_shells: RESERVE_SHELLS,
                        extra: shells(TARGET_SHELL),
                        // An internal deploy carries method id 0.
                        method_id: 0,
                        body: envelope,
                    },
                )
            }
            (Caller::External(_), generated::methods::PROBE_POKE) => {
                let body = input.message.body();
                if body.len() != 80 {
                    return MessageOutput::failure(generated::errors::INVALID_CALL);
                }
                let mut dapp_id = [0; 32];
                let mut account_id = [0; 32];
                dapp_id.copy_from_slice(&body[..32]);
                account_id.copy_from_slice(&body[32..64]);
                let value = u128::from_le_bytes(body[64..80].try_into().expect("16 bytes"));
                data[POKES] = data[POKES].wrapping_add(1);
                let out = MessageOutput::success(StateUpdate::FullReplace(data));
                with_callback(
                    out,
                    OutboundIntent {
                        input_index: 0,
                        destination: AccountAddress {
                            dapp_id,
                            account_id,
                        },
                        fuel_fee_shells: RESERVE_SHELLS,
                        extra: shells(value),
                        method_id: generated::methods::PROBE_TOUCH,
                        body: vec![],
                    },
                )
            }
            (Caller::Internal(_), generated::methods::PROBE_TOUCH) => {
                data[TOUCHES] = data[TOUCHES].wrapping_add(1);
                MessageOutput::success(StateUpdate::FullReplace(data))
            }
            _ => MessageOutput::failure(generated::errors::INVALID_CALL),
        }
    }
}

avm_contract_sdk::export_message_contract!(FrozenLocalProbe);
