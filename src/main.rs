//! Retro Emulator - Main Application Entry Point
//! 
//! This is the main entry point for the retro computing emulator application.
//! It handles initialization, thread management, and coordination between
//! the emulation engine, display system, and user interface.

mod config;

use libretro::machine::apple_iie_e_display::{
    DISPLAY_HEIGHT, DISPLAY_SCALE, DISPLAY_WIDTH, Display,
};
use libretro::machine::{AppleIIe, Machine};
use libretro::{DisplayCommand, EmulatorCommand};
use log::{debug, error, info, warn};
use pixels::{Pixels, SurfaceTexture};
use std::io::Write;
use std::sync::{Arc, mpsc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::thread::sleep;
use std::time::Duration;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoop};
use tao::window::WindowBuilder;
use libretro::error::{EmulatorError, EmulatorResult};
use crate::config::{Config, MachineType};

/// Application-specific error types extending the core emulator errors.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Display initialization error: {0}")]
    DisplayError(String),
    
    #[error("Thread management error: {0}")]
    ThreadError(String),
    
    #[error("Emulation error: {0}")]
    EmulationError(String),
    
    #[error("Configuration error: {0}")]
    ConfigError(#[from] EmulatorError),
    
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
}

/// Result type alias for application operations.
pub type AppResult<T> = Result<T, AppError>;

/// Manages the emulation thread and its lifecycle with proper error handling.
struct EmulationThread {
    handle: Option<thread::JoinHandle<EmulatorResult<()>>>,
    shutdown_flag: Arc<AtomicBool>,
    thread_name: String,
}

impl EmulationThread {
    /// Creates a new emulation thread with the given configuration and channels.
    fn new(
        config: Config,
        cmd_rx: mpsc::Receiver<EmulatorCommand>,
        gui_tx: mpsc::Sender<DisplayCommand>,
        shutdown_flag: Arc<AtomicBool>,
    ) -> Self {
        let thread_name = format!("emulation-thread-{:?}", thread::current().id());
        
        let handle = thread::Builder::new()
            .name(thread_name.clone())
            .spawn(move || {
                info!("Emulation thread '{}' started", thread_name);
                run_emulation_thread(config, cmd_rx, gui_tx, shutdown_flag)
            })
            .map_err(|e| AppError::ThreadError(format!("Failed to spawn emulation thread: {}", e)))
            .unwrap();
        
        Self {
            handle: Some(handle),
            shutdown_flag,
            thread_name,
        }
    }
    
    /// Gracefully shuts down the emulation thread with timeout.
    fn shutdown(mut self) -> AppResult<()> {
        info!("Shutting down emulation thread '{}'", self.thread_name);
        self.shutdown_flag.store(true, Ordering::Relaxed);
        
        if let Some(handle) = self.handle.take() {
            match handle.join() {
                Ok(result) => {
                    if let Err(e) = result {
                        error!("Emulation thread '{}' returned error: {}", self.thread_name, e);
                    }
                }
                Err(e) => {
                    return Err(AppError::ThreadError(format!("Failed to join emulation thread '{}': {:?}", self.thread_name, e)));
                }
            }
        }
        
        info!("Emulation thread '{}' shutdown complete", self.thread_name);
        Ok(())
    }
}

/// Runs the main emulation loop in a separate thread with comprehensive error handling.
///
/// This function manages the complete emulation lifecycle including:
/// - Machine initialization based on configuration
/// - Disk image loading with error recovery
/// - Timing thread management for CPU cycles and video refresh
/// - Command processing and state management
/// - Graceful shutdown handling
fn run_emulation_thread(
    config: Config,
    cmd_rx: mpsc::Receiver<EmulatorCommand>,
    gui_tx: mpsc::Sender<DisplayCommand>,
    shutdown_flag: Arc<AtomicBool>,
) -> EmulatorResult<()> {
    let thread_name = thread::current().name().unwrap_or("unknown").to_string();
    info!("[{}] Starting emulation thread", thread_name);
    
    // Create channels for timing events
    let (cycle_tx, cycle_rx) = mpsc::channel::<()>();
    let (draw_tx, draw_rx) = mpsc::channel::<()>();
    let gui2 = gui_tx.clone();
    
    // Initialize machine based on configuration with comprehensive error handling
    let mut machine: Box<dyn Machine> = match &config.machine {
        MachineType::AppleIiE { disk1, disk2, freq } => {
            info!("[{}] Initializing Apple IIe emulation at {} kHz", thread_name, freq);
            
            let mut apple_iie = AppleIIe::new(gui_tx);
            
            // Load disk images with detailed error reporting
            if let Some(disk1_path) = disk1 {
                info!("[{}] Attempting to load disk 1: {}", thread_name, disk1_path.display());
                match config.open_file(disk1_path) {
                    Ok(file) => {
                        info!("[{}] Successfully loaded disk 1: {}", thread_name, disk1_path.display());
                        apple_iie.load_disk1(file);
                    }
                    Err(e) => {
                        warn!("[{}] Failed to load disk 1: {}. Continuing without disk 1.", thread_name, e);
                        // Continue execution - disk loading failure is not fatal
                    }
                }
            }
            
            if let Some(disk2_path) = disk2 {
                info!("[{}] Attempting to load disk 2: {}", thread_name, disk2_path.display());
                match config.open_file(disk2_path) {
                    Ok(file) => {
                        info!("[{}] Successfully loaded disk 2: {}", thread_name, disk2_path.display());
                        apple_iie.load_disk2(file);
                    }
                    Err(e) => {
                        warn!("[{}] Failed to load disk 2: {}. Continuing without disk 2.", thread_name, e);
                        // Continue execution - disk loading failure is not fatal
                    }
                }
            }
            
            // Start timing threads with proper error handling
            let period = 1_000_000_000 / freq; // Convert to nanoseconds
            info!("[{}] CPU frequency: {} kHz, cycle period: {} ns", thread_name, freq, period);
            
            // CPU cycle timing thread
            let cycle_flag = shutdown_flag.clone();
            let cycle_tx_clone = cycle_tx.clone();
            let cycle_thread_name = format!("{}-cpu-cycle", thread_name);
            thread::Builder::new()
                .name(cycle_thread_name.clone())
                .spawn(move || {
                    info!("[{}] CPU cycle timing thread started", cycle_thread_name);
                    let mut cycle_count = 0u64;
                    
                    while !cycle_flag.load(Ordering::Relaxed) {
                        sleep(Duration::from_nanos(period as u64));
                        if let Err(e) = cycle_tx_clone.send(()) {
                            debug!("[{}] Cycle channel closed: {}", cycle_thread_name, e);
                            break;
                        }
                        cycle_count += 1;
                        
                        // Log cycle count periodically for debugging
                        if cycle_count % 1_000_000 == 0 {
                            debug!("[{}] Processed {} CPU cycles", cycle_thread_name, cycle_count);
                        }
                    }
                    
                    info!("[{}] CPU cycle timing thread shutting down after {} cycles", cycle_thread_name, cycle_count);
                })
                .map_err(|e| EmulatorError::Thread(format!("Failed to spawn CPU cycle thread: {}", e)))?;
            
            // Video refresh timing thread
            let draw_flag = shutdown_flag.clone();
            let draw_tx_clone = draw_tx.clone();
            let draw_thread_name = format!("{}-video-refresh", thread_name);
            thread::Builder::new()
                .name(draw_thread_name.clone())
                .spawn(move || {
                    info!("[{}] Video refresh timing thread started (1 kHz)", draw_thread_name);
                    let mut frame_count = 0u64;
                    
                    while !draw_flag.load(Ordering::Relaxed) {
                        sleep(Duration::from_millis(1));
                        if let Err(e) = draw_tx_clone.send(()) {
                            debug!("[{}] Draw channel closed: {}", draw_thread_name, e);
                            break;
                        }
                        frame_count += 1;
                        
                        // Log frame count periodically for debugging
                        if frame_count % 10_000 == 0 {
                            debug!("[{}] Processed {} video frames", draw_thread_name, frame_count);
                        }
                    }
                    
                    info!("[{}] Video refresh timing thread shutting down after {} frames", draw_thread_name, frame_count);
                })
                .map_err(|e| EmulatorError::Thread(format!("Failed to spawn video refresh thread: {}", e)))?;
            
            Box::new(apple_iie)
        }
    };
    
    let mut is_running = false;
    let mut cycle_count = 0u64;
    let mut command_count = 0u64;
    
    info!("[{}] Emulation thread initialized, entering main loop", thread_name);
    
    // Main emulation loop with comprehensive error handling
    while !shutdown_flag.load(Ordering::Relaxed) {
        let mut work_done = false;
        
        // Handle cycle events with performance monitoring
        while let Ok(()) = cycle_rx.try_recv() {
            if is_running {
                machine.cycle();
                cycle_count += 1;
                work_done = true;
            }
        }
        
        // Handle draw events with error recovery
        while let Ok(()) = draw_rx.try_recv() {
            if let Err(e) = gui2.send(DisplayCommand::Redraw) {
                debug!("[{}] GUI channel closed: {}", thread_name, e);
                break;
            }
            work_done = true;
        }
        
        // Handle emulator commands with comprehensive logging
        while let Ok(cmd) = cmd_rx.try_recv() {
            command_count += 1;
            work_done = true;
            
            match cmd {
                EmulatorCommand::Cycle => {
                    machine.cycle();
                    cycle_count += 1;
                    debug!("[{}] Manual cycle command executed", thread_name);
                },
                EmulatorCommand::Step => {
                    machine.step();
                    debug!("[{}] Step command executed", thread_name);
                },
                EmulatorCommand::Run => {
                    if !is_running {
                        is_running = true;
                        info!("[{}] Emulation started (command #{})", thread_name, command_count);
                    }
                }
                EmulatorCommand::Stop => {
                    if is_running {
                        is_running = false;
                        info!("[{}] Emulation stopped (command #{})", thread_name, command_count);
                    }
                    debug!("Emulation stopped");
                }
                EmulatorCommand::Reset => {
                    machine.reset();
                    info!("Machine reset");
                }
            }
        }
        
        // Small sleep to prevent busy waiting
        sleep(Duration::from_micros(100));
    }
    
    info!("Emulation thread shutting down");
    Ok(())
}

/// Manages the terminal interface thread for user commands.
struct TerminalThread {
    handle: Option<thread::JoinHandle<()>>,
    shutdown_flag: Arc<AtomicBool>,
}

impl TerminalThread {
    /// Creates a new terminal interface thread.
    fn new(
        cmd_tx: mpsc::Sender<EmulatorCommand>,
        gui_tx: mpsc::Sender<DisplayCommand>,
        shutdown_flag: Arc<AtomicBool>,
    ) -> Self {
        let shutdown = shutdown_flag.clone();
        let handle = thread::spawn(move || {
            run_terminal_interface(cmd_tx, gui_tx, shutdown);
        });
        
        Self {
            handle: Some(handle),
            shutdown_flag,
        }
    }
    
    /// Gracefully shuts down the terminal thread.
    fn shutdown(mut self) -> AppResult<()> {
        info!("Shutting down terminal thread");
        self.shutdown_flag.store(true, Ordering::Relaxed);
        
        if let Some(handle) = self.handle.take() {
            handle.join()
                .map_err(|e| AppError::ThreadError(format!("Failed to join terminal thread: {:?}", e)))?;
        }
        
        Ok(())
    }
}

/// Runs the terminal interface for user interaction.
fn run_terminal_interface(
    cmd_tx: mpsc::Sender<EmulatorCommand>,
    gui_tx: mpsc::Sender<DisplayCommand>,
    shutdown_flag: Arc<AtomicBool>,
) {
    use std::io::{BufRead, BufReader};
    
    info!("Starting terminal interface");
    
    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    
    let mut is_running = false;
    
    // Set up Ctrl+C handler
    let (ctrlc_tx, ctrlc_rx) = mpsc::channel::<()>();
    if let Err(e) = ctrlc::set_handler(move || {
        if let Err(e) = ctrlc_tx.send(()) {
            error!("Error sending Ctrl+C signal: {}", e);
        }
    }) {
        error!("Failed to set Ctrl+C handler: {}", e);
    }
    
    println!("Retro Emulator - Type 'help' for commands");
    
    while !shutdown_flag.load(Ordering::Relaxed) {
        // Handle Ctrl+C
        if let Ok(_) = ctrlc_rx.try_recv() {
            is_running = false;
            if let Err(e) = cmd_tx.send(EmulatorCommand::Stop) {
                error!("Failed to send stop command: {}", e);
                break;
            }
            println!("\nEmulation stopped (Ctrl+C)");
        }
        
        if !is_running {
            print!("retro> ");
            if let Err(e) = std::io::stdout().flush() {
                error!("Failed to flush stdout: {}", e);
                break;
            }
            
            let mut input = String::new();
            match reader.read_line(&mut input) {
                Ok(0) => {
                    info!("EOF detected, shutting down");
                    break;
                }
                Ok(_) => {
                    let command = input.trim();
                    match command {
                        "continue" | "c" => {
                            is_running = true;
                            if let Err(e) = cmd_tx.send(EmulatorCommand::Run) {
                                error!("Failed to send run command: {}", e);
                                break;
                            }
                        }
                        "stop" | "s" => {
                            is_running = false;
                            if let Err(e) = cmd_tx.send(EmulatorCommand::Stop) {
                                error!("Failed to send stop command: {}", e);
                                break;
                            }
                        }
                        "step" => {
                            if let Err(e) = cmd_tx.send(EmulatorCommand::Step) {
                                error!("Failed to send step command: {}", e);
                                break;
                            }
                        }
                        "reset" | "r" => {
                            if let Err(e) = cmd_tx.send(EmulatorCommand::Reset) {
                                error!("Failed to send reset command: {}", e);
                                break;
                            }
                        }
                        "clear" => {
                            print!("\x1B[2J\x1B[1;1H");
                        }
                        "help" | "h" | "?" => {
                            println!("Available commands:");
                            println!("  continue, c  - Start/resume emulation");
                            println!("  stop, s      - Stop emulation");
                            println!("  step         - Execute single step");
                            println!("  reset, r     - Reset the machine");
                            println!("  clear        - Clear terminal screen");
                            println!("  help, h, ?   - Show this help");
                            println!("  quit, q      - Exit emulator");
                            println!("  Ctrl+C       - Stop emulation");
                        }
                        "quit" | "q" => {
                            info!("Quit command received");
                            break;
                        }
                        "" => continue,
                        _ => {
                            println!("Unknown command: {}", command);
                            println!("Type 'help' for available commands");
                        }
                    }
                }
                Err(e) => {
                    error!("Error reading input: {}", e);
                    break;
                }
            }
        } else {
            // Emulation is running, just check for stop commands
            sleep(Duration::from_millis(100));
        }
    }
    
    info!("Terminal interface shutting down");
}

/// Manages the display thread for rendering the emulator output.
struct DisplayThread {
    handle: Option<thread::JoinHandle<()>>,
    shutdown_flag: Arc<AtomicBool>,
}

impl DisplayThread {
    /// Creates a new display thread.
    fn new(
        gui_rx: mpsc::Receiver<DisplayCommand>,
        shutdown_flag: Arc<AtomicBool>,
    ) -> Self {
        let shutdown = shutdown_flag.clone();
        let handle = thread::spawn(move || {
            if let Err(e) = run_display_thread(gui_rx, shutdown) {
                error!("Display thread error: {}", e);
            }
        });
        
        Self {
            handle: Some(handle),
            shutdown_flag,
        }
    }
    
    /// Gracefully shuts down the display thread.
    fn shutdown(mut self) -> AppResult<()> {
        info!("Shutting down display thread");
        self.shutdown_flag.store(true, Ordering::Relaxed);
        
        if let Some(handle) = self.handle.take() {
            handle.join()
                .map_err(|e| AppError::ThreadError(format!("Failed to join display thread: {:?}", e)))?;
        }
        
        Ok(())
    }
}

/// Runs the display thread for rendering emulator output.
fn run_display_thread(
    gui_rx: mpsc::Receiver<DisplayCommand>,
    shutdown_flag: Arc<AtomicBool>,
) -> AppResult<()> {
    info!("Starting display thread");
    
    let event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("Retro Emulator")
        .with_inner_size(LogicalSize::new(
            (DISPLAY_WIDTH * DISPLAY_SCALE as usize) as f64,
            (DISPLAY_HEIGHT * DISPLAY_SCALE as usize) as f64,
        ))
        .build(&event_loop)
        .map_err(|e| AppError::DisplayError(format!("Failed to create window: {}", e)))?;
    
    let mut pixels = {
        let window_size = window.inner_size();
        let surface_texture = SurfaceTexture::new(window_size.width, window_size.height, &window);
        Pixels::new(DISPLAY_WIDTH as u32, DISPLAY_HEIGHT as u32, surface_texture)
            .map_err(|e| AppError::DisplayError(format!("Failed to create pixels: {}", e)))?
    };
    
    let mut display = Display::new();
    
    info!("Display system initialized");
    
    event_loop.run(move |event, _, control_flow| {
        if shutdown_flag.load(Ordering::Relaxed) {
            *control_flow = ControlFlow::Exit;
            return;
        }
        
        match event {
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => {
                    info!("Window close requested");
                    *control_flow = ControlFlow::Exit;
                }
                WindowEvent::Resized(size) => {
                    if let Err(e) = pixels.resize_surface(size.width, size.height) {
                        error!("Failed to resize pixels surface: {}", e);
                    }
                }
                _ => {}
            }
            Event::MainEventsCleared => {
                window.request_redraw();
            }
            Event::RedrawRequested(_) => {
                // Handle display commands
                while let Ok(cmd) = gui_rx.try_recv() {
                    match cmd {
                        DisplayCommand::Redraw => {
                            // display.redraw(pixels.frame_mut());
                            if let Err(e) = pixels.render() {
                                error!("Failed to render pixels: {}", e);
                            }
                        }
                        DisplayCommand::Write(_, _) => {}
                        DisplayCommand::Exit(_) => {}
                    }
                }
            }
            _ => {}
        }
    });
}

/// Application state manager for coordinating shutdown.
struct AppState {
    emulation_thread: Option<EmulationThread>,
    terminal_thread: Option<TerminalThread>,
    display_thread: Option<DisplayThread>,
    shutdown_flag: Arc<AtomicBool>,
}

impl AppState {
    fn new() -> Self {
        Self {
            emulation_thread: None,
            terminal_thread: None,
            display_thread: None,
            shutdown_flag: Arc::new(AtomicBool::new(false)),
        }
    }
    
    fn start_threads(&mut self, config: Config) -> AppResult<()> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<EmulatorCommand>();
        let (gui_tx, gui_rx) = mpsc::channel::<DisplayCommand>();
        
        self.emulation_thread = Some(EmulationThread::new(
            config,
            cmd_rx,
            gui_tx.clone(),
            self.shutdown_flag.clone(),
        ));
        
        self.terminal_thread = Some(TerminalThread::new(
            cmd_tx,
            gui_tx,
            self.shutdown_flag.clone(),
        ));
        
        self.display_thread = Some(DisplayThread::new(
            gui_rx,
            self.shutdown_flag.clone(),
        ));
        
        Ok(())
    }
    
    fn shutdown(mut self) -> AppResult<()> {
        info!("Initiating application shutdown");
        
        // Signal all threads to shutdown
        self.shutdown_flag.store(true, Ordering::Relaxed);
        
        // Wait for threads to complete
        if let Some(thread) = self.emulation_thread.take() {
            thread.shutdown()?;
        }
        
        if let Some(thread) = self.terminal_thread.take() {
            thread.shutdown()?;
        }
        
        if let Some(thread) = self.display_thread.take() {
            thread.shutdown()?;
        }
        
        info!("Application shutdown complete");
        Ok(())
    }
}

/// Main application entry point.
fn main() -> AppResult<()> {
    // Initialize configuration
    let config = Config::load()?;
    
    info!("Starting Retro Emulator v{}", env!("CARGO_PKG_VERSION"));
    info!("Machine: {:?}", config.machine);
    info!("Base path: {}", config.base_path().display());
    
    // Create and start application state
    let mut app_state = AppState::new();
    app_state.start_threads(config)?;
    
    // Keep main thread alive until shutdown
    // Note: In a real implementation, you might want to handle signals here
    // or implement a proper main loop
    
    info!("Application initialized successfully");
    
    // For now, we'll just wait indefinitely
    // In a production environment, you'd want proper signal handling
    loop {
        thread::sleep(Duration::from_secs(1));
        
        // Check if we should shutdown (this is a simple implementation)
        // In practice, you'd want proper signal handling or other shutdown mechanisms
        if app_state.shutdown_flag.load(Ordering::Relaxed) {
            break;
        }
    }
    
    // Shutdown gracefully
    app_state.shutdown()
}
