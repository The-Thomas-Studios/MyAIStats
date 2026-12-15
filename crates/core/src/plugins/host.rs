//! The sandbox: wasmtime running a plugin component with no capabilities.
//!
//! - No WASI and no other host functions: every import the component declares is linked to a
//!   function that traps, so a plugin that touches the filesystem, network, clock, environment
//!   or randomness stops with an error.
//! - Fuel: a budget of instructions per call, so a loop cannot hang the app.
//! - Memory: a cap on linear memory and tables.
//! - Each call runs in a fresh instance: nothing carries over between files except the state
//!   the plugin returns, which the host stores.

use anyhow::{anyhow, Context, Result};
use wasmtime::component::{Component, Linker};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder, Trap};

mod bindings {
    wasmtime::component::bindgen!({
        path: "../plugin-sdk/wit",
        world: "source",
    });
}

pub use bindings::myaistats::source::types::{ParseResult, PluginInfo, UsageEvent};
use bindings::SourcePre;

/// Resource limits of one call.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Fuel for `describe`.
    pub describe_fuel: u64,
    /// Fuel for `parse`: a base plus a budget per input byte.
    pub parse_fuel_base: u64,
    pub parse_fuel_per_byte: u64,
    /// Linear memory cap in bytes.
    pub memory: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            describe_fuel: 50_000_000,
            parse_fuel_base: 200_000_000,
            parse_fuel_per_byte: 500,
            memory: 256 << 20,
        }
    }
}

struct Ctx {
    limits: StoreLimits,
}

/// Compiles and runs plugins.
pub struct Host {
    engine: Engine,
    pub limits: Limits,
}

/// A compiled plugin, ready to instantiate.
#[derive(Clone)]
pub struct Loaded {
    pre: SourcePre<Ctx>,
}

/// Why a call failed. Every variant disables the plugin.
#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    OutOfFuel,
    OutOfMemory,
    /// A trap: a panic, `unreachable`, or a call to a host import (no capabilities).
    Trap(String),
    /// The plugin returned an error.
    Plugin(String),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::OutOfFuel => write!(
                f,
                "stopped: it used up its instruction budget (endless loop?)"
            ),
            CallError::OutOfMemory => {
                write!(f, "stopped: it tried to use more than its memory limit")
            }
            CallError::Trap(m) => write!(f, "crashed: {m}"),
            CallError::Plugin(m) => write!(f, "reported an error: {m}"),
        }
    }
}

/// Keep plugin-provided text short and printable.
pub fn clean_message(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect();
    t.trim().to_string()
}

impl Host {
    pub fn new() -> Result<Self> {
        let mut cfg = Config::new();
        cfg.consume_fuel(true);
        cfg.wasm_component_model(true);
        cfg.max_wasm_stack(1 << 20);
        let engine = Engine::new(&cfg).map_err(|e| anyhow!("{e}"))?;
        Ok(Self {
            engine,
            limits: Limits::default(),
        })
    }

    /// Compile a component. Fails for anything that is not a valid component.
    pub fn compile(&self, wasm: &[u8]) -> Result<Loaded> {
        let component = Component::new(&self.engine, wasm)
            .map_err(|e| anyhow!("{e:#}"))
            .context("not a valid WebAssembly component")?;
        let mut linker = Linker::<Ctx>::new(&self.engine);
        // No capabilities: every import traps when called.
        linker
            .define_unknown_imports_as_traps(&component)
            .map_err(|e| anyhow!("{e:#}"))?;
        let pre = linker
            .instantiate_pre(&component)
            .map_err(|e| anyhow!("{e:#}"))?;
        let pre = SourcePre::new(pre)
            .map_err(|e| anyhow!("{e:#}"))
            .context("the component does not implement myaistats:source@0.1.0")?;
        Ok(Loaded { pre })
    }

    fn store(&self, fuel: u64) -> Store<Ctx> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(self.limits.memory)
            .table_elements(1 << 20)
            .instances(16)
            .tables(16)
            .memories(4)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(&self.engine, Ctx { limits });
        store.limiter(|c| &mut c.limits);
        // Fuel is enabled on the engine, so this cannot fail.
        let _ = store.set_fuel(fuel);
        store
    }

    fn classify(e: wasmtime::Error) -> CallError {
        if let Some(t) = e.downcast_ref::<Trap>() {
            if *t == Trap::OutOfFuel {
                return CallError::OutOfFuel;
            }
        }
        let chain: Vec<String> = e.chain().map(|c| c.to_string()).collect();
        if chain
            .iter()
            .any(|m| m.contains("growing memory") || m.contains("memory growth failure"))
        {
            return CallError::OutOfMemory;
        }
        let root = e.root_cause().to_string();
        let first = root.lines().next().unwrap_or("trap");
        CallError::Trap(clean_message(first))
    }

    pub fn describe(&self, p: &Loaded) -> Result<PluginInfo, CallError> {
        let mut store = self.store(self.limits.describe_fuel);
        let inst = p.pre.instantiate(&mut store).map_err(Self::classify)?;
        inst.call_describe(&mut store).map_err(Self::classify)
    }

    pub fn parse(&self, p: &Loaded, bytes: &[u8], state: &[u8]) -> Result<ParseResult, CallError> {
        let fuel = self.limits.parse_fuel_base.saturating_add(
            self.limits
                .parse_fuel_per_byte
                .saturating_mul(bytes.len() as u64),
        );
        let mut store = self.store(fuel);
        let inst = p.pre.instantiate(&mut store).map_err(Self::classify)?;
        match inst.call_parse(&mut store, bytes, state) {
            Ok(Ok(r)) => Ok(r),
            Ok(Err(msg)) => Err(CallError::Plugin(clean_message(&msg))),
            Err(e) => Err(Self::classify(e)),
        }
    }
}
