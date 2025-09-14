use crate::error::EmulatorResult;

/**
 * 6502 Emulator Module
 *
 * This module provides a comprehensive 6502 CPU emulator with support for
 * all official opcodes, memory management, interrupt handling, and debugging features.
 */

pub mod memory;
pub mod cpu;
pub mod machine;
// pub mod debug;
// pub mod tests;

// pub use cpu::MOS6502;
// pub use memory::Memory;
// pub use debug::Debugger;
pub mod error;


pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Library initialization function
pub fn initialize() -> EmulatorResult<()> {
    // Initialize logging
    env_logger::init();

    Ok(())
}

/// Library cleanup function
pub fn cleanup() -> EmulatorResult<()> {
    // Cleanup any global resources
    Ok(())
}
pub enum DisplayCommand {
    Write(usize, u8),
    Redraw,
    Exit(u8),
}

pub enum EmulatorCommand {
    Cycle,
    Step,
    Run,
    Stop,
    Reset,
}

