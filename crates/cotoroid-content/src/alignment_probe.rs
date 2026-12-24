// SPDX-License-Identifier: GPL-3.0-or-later

//! The side a script moves the alignment to, where its instructions do not
//! name it.
//!
//! KotOR II's usual scripts hand an amount to a helper that works out the side
//! from its sign, over several branches. [`analyze`](crate::script_effects)
//! does not follow that. The script is run once instead, in the script VM,
//! against a host that does nothing and answers every routine with the zero of
//! its type, and the side it passes to `AdjustAlignment` is noted.

use cotoroid_formats::ncs::Ncs;
use cotoroid_ncs::ActionRegistry;
use cotoroid_ncs::vm::{ActionCall, Host, HostError, HostValue, Program, ScriptContext, Vm};

use crate::script_effects::{ArgValue, Const, EffectKind, ScriptEffects};

/// Notes the sides; `asked` is set when the script reads what a conversation
/// hands it, which the zero answers say nothing about.
#[derive(Default)]
struct Probe {
    sides: Vec<i32>,
    asked: bool,
}

impl Host for Probe {
    fn call(&mut self, call: ActionCall<'_>) -> Result<HostValue, HostError> {
        match call.routine.name.as_str() {
            "AdjustAlignment" => {
                if let Some(HostValue::Int(side)) = call.args.get(1) {
                    self.sides.push(*side);
                }
            }
            "GetScriptParameter" | "GetScriptStringParameter" => self.asked = true,
            _ => {}
        }
        Ok(HostValue::default_of(call.routine.ret).unwrap_or(HostValue::Void))
    }
}

/// Fills in the side of the `AdjustAlignment` calls of `fx` the analysis left
/// open, when one run of the script names one side only.
pub(crate) fn resolve_sides(fx: &mut ScriptEffects, ncs: &Ncs, registry: &ActionRegistry) {
    let open = |fx: &ScriptEffects| {
        fx.effects.iter().any(|e| {
            e.kind == EffectKind::Alignment && !e.args.first().is_some_and(ArgValue::is_single)
        })
    };
    if !open(fx) {
        return;
    }
    let Ok(program) = Program::from_ncs("probe", ncs.clone()) else {
        return;
    };
    let mut probe = Probe::default();
    let _ = Vm::new(registry).run(&program, &ScriptContext::default(), &mut probe);
    let Some(&side) = probe.sides.first() else {
        return;
    };
    if probe.asked || probe.sides.iter().any(|s| *s != side) {
        return;
    }
    for e in &mut fx.effects {
        if e.kind == EffectKind::Alignment
            && let Some(arg) = e.args.first_mut()
            && !arg.is_single()
        {
            *arg = ArgValue::Const(Const::Int(side));
        }
    }
}
