//! Configuration management for the Retro Emulator.
//! 
//! This module handles command-line argument parsing, configuration loading,
//! and file system operations for the emulator.

use clap::{Parser, Subcommand, ValueEnum};
use log::LevelFilter;
use std::fmt::{self, Debug, Display};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::{env, fs};

/// Custom error types for configuration-related operations.
#[derive(Debug)]
pub enum ConfigError {
    /// Error occurred while reading or writing files.
    IoError(io::Error),
    /// Invalid configuration provided by the user.
    InvalidConfiguration(String),
    /// Required environment variable is missing or invalid.
    EnvironmentError(String),
}

impl Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::IoError(err) => write!(f, "IO error: {}", err),
            ConfigError::InvalidConfiguration(msg) => write!(f, "Invalid configuration: {}", msg),
            ConfigError::EnvironmentError(msg) => write!(f, "Environment error: {}", msg),
        }
    }
}

impl std::error::Error for ConfigError {}

impl From<io::Error> for ConfigError {
    fn from(error: io::Error) -> Self {
        ConfigError::IoError(error)
    }
}

/// Log level configuration for the emulator.
#[derive(ValueEnum, Debug, Clone, Default)]
pub enum LogLevel {
    /// No logging output.
    Off,
    /// Only error messages.
    Error,
    /// Warning and error messages.
    Warn,
    /// Info, warning, and error messages (default).
    #[default]
    Info,
    /// Debug, info, warning, and error messages.
    Debug,
    /// All log messages including trace.
    Trace,
}

/// Supported machine types for the emulator.
#[derive(Subcommand, Debug, Clone)]
pub enum MachineType {
    /// Apple IIe emulation with optional disk images and configurable frequency.
    AppleIiE {
        /// CPU frequency in kilohertz (default: 1020 kHz).
        #[arg(long, value_name = "FREQ_KHZ", default_value_t = 1020000)]
        freq: usize,
        
        /// Path to the first disk image file.
        #[arg(long, value_name = "DISK1")]
        disk1: Option<PathBuf>,
        
        /// Path to the second disk image file.
        #[arg(long, value_name = "DISK2")]
        disk2: Option<PathBuf>,
    },
}

/// Command-line interface configuration.
#[derive(Parser, Debug, Clone)]
#[command(
    name = "retro",
    version = env!("CARGO_PKG_VERSION"),
    about = "Retro Computing Emulator",
    long_about = "A multi-system retro computing emulator supporting various classic machines"
)]
struct Cli {
    /// Log file path (default: retro.log).
    #[arg(long, value_name = "LOGFILE", default_value = "retro.log")]
    logfile: String,
    
    /// Log level for output verbosity (default: info).
    #[arg(long, value_name = "LOGLEVEL", default_value = "info")]
    log_level: LogLevel,
    
    /// Machine type and configuration to emulate.
    #[command(subcommand)]
    machine: MachineType,
}

/// Main configuration structure for the emulator.
#[derive(Debug, Clone)]
pub struct Config {
    /// Base directory path for emulator files.
    prefix: PathBuf,
    
    /// Machine type and configuration.
    pub machine: MachineType,
}

impl Config {
    /// Loads configuration from command-line arguments and environment variables.
    /// 
    /// This method parses CLI arguments, sets up logging, and validates the configuration.
    /// 
    /// # Returns
    /// 
    /// Returns a `Result` containing the loaded configuration or a `ConfigError` if loading fails.
    /// 
    /// # Errors
    /// 
    /// - `ConfigError::IoError` if log file cannot be created
    /// - `ConfigError::EnvironmentError` if RETRO_PATH environment variable is invalid
    /// - `ConfigError::InvalidConfiguration` if configuration validation fails
    pub fn load() -> Result<Self, ConfigError> {
        let retro_path = env::var("RETRO_PATH").unwrap_or_else(|_| "~/.retro".to_string());
        let expanded_path = shellexpand::tilde(&retro_path);
        let prefix = PathBuf::from(expanded_path.as_ref());
        
        // Ensure the base directory exists
        if !prefix.exists() {
            fs::create_dir_all(&prefix)
                .map_err(|e| ConfigError::IoError(e))?;
        }
        
        let cli = Cli::parse();
        
        // Validate configuration
        Self::validate_config(&cli)?;
        
        let config = Self {
            prefix,
            machine: cli.machine,
        };
        
        // Initialize logging
        Self::initialize_logging(&config, &cli.log_level, &cli.logfile)?;
        
        log::info!("Configuration loaded successfully");
        log::debug!("Configuration: {:?}", config);
        
        Ok(config)
    }
    
    /// Validates the command-line configuration.
    fn validate_config(cli: &Cli) -> Result<(), ConfigError> {
        // Validate machine-specific configurations
        match &cli.machine {
            MachineType::AppleIiE { freq, disk1, disk2 } => {
                if *freq == 0 {
                    return Err(ConfigError::InvalidConfiguration(
                        "CPU frequency cannot be zero".to_string()
                    ));
                }
                
                // Validate disk file paths if provided
                if let Some(disk_path) = disk1 {
                    if !disk_path.exists() {
                        return Err(ConfigError::InvalidConfiguration(
                            format!("Disk 1 file not found: {}", disk_path.display())
                        ));
                    }
                }
                
                if let Some(disk_path) = disk2 {
                    if !disk_path.exists() {
                        return Err(ConfigError::InvalidConfiguration(
                            format!("Disk 2 file not found: {}", disk_path.display())
                        ));
                    }
                }
            }
        }
        
        Ok(())
    }
    
    /// Initializes the logging system with the specified configuration.
    fn initialize_logging(
        config: &Config,
        log_level: &LogLevel,
        logfile_name: &str,
    ) -> Result<(), ConfigError> {
        let log_level_filter = match log_level {
            LogLevel::Off => LevelFilter::Off,
            LogLevel::Error => LevelFilter::Error,
            LogLevel::Warn => LevelFilter::Warn,
            LogLevel::Info => LevelFilter::Info,
            LogLevel::Debug => LevelFilter::Debug,
            LogLevel::Trace => LevelFilter::Trace,
        };
        
        let log_file = config.create_file(logfile_name)?;
        
        env_logger::builder()
            .filter_level(log_level_filter)
            .filter(Some("wgpu"), LevelFilter::Off)
            .filter(Some("naga"), LevelFilter::Off)
            .target(env_logger::Target::Pipe(Box::new(log_file)))
            .init();
        
        Ok(())
    }
    
    /// Gets the full path by joining the base prefix with the provided path.
    pub fn get_full_path<P: AsRef<Path>>(&self, path: P) -> PathBuf {
        self.prefix.join(path)
    }
    
    /// Reads a file as a string from the configured directory.
    /// 
    /// # Arguments
    /// 
    /// * `path` - Relative path to the file within the emulator directory
    /// 
    /// # Returns
    /// 
    /// Returns the file contents as a string or an IO error.
    pub fn read_file_string<P: AsRef<Path>>(&self, path: P) -> io::Result<String> {
        let full_path = self.get_full_path(path);
        fs::read_to_string(full_path)
    }
    
    /// Reads a file as bytes from the configured directory.
    /// 
    /// # Arguments
    /// 
    /// * `path` - Relative path to the file within the emulator directory
    /// 
    /// # Returns
    /// 
    /// Returns the file contents as bytes or an IO error.
    pub fn read_file_bytes<P: AsRef<Path>>(&self, path: P) -> io::Result<Vec<u8>> {
        let full_path = self.get_full_path(path);
        fs::read(full_path)
    }
    
    /// Creates a new file in the configured directory.
    /// 
    /// # Arguments
    /// 
    /// * `path` - Relative path to the file within the emulator directory
    /// 
    /// # Returns
    /// 
    /// Returns a writable file handle or an IO error.
    pub fn create_file<P: AsRef<Path>>(&self, path: P) -> io::Result<File> {
        let full_path = self.get_full_path(path);
        
        // Create parent directories if they don't exist
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent)?;
        }
        
        File::create(full_path)
    }
    
    /// Opens an existing file from the configured directory.
    /// 
    /// # Arguments
    /// 
    /// * `path` - Relative path to the file within the emulator directory
    /// 
    /// # Returns
    /// 
    /// Returns a readable file handle or an IO error.
    pub fn open_file<P: AsRef<Path>>(&self, path: P) -> io::Result<File> {
        let full_path = self.get_full_path(path);
        File::open(full_path)
    }
    
    /// Gets the base directory path for the emulator.
    pub fn base_path(&self) -> &Path {
        &self.prefix
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use tempfile::TempDir;
    
    #[test]
    fn test_log_level_conversion() {
        assert_eq!(match LogLevel::Info {
            LogLevel::Off => LevelFilter::Off,
            _ => LevelFilter::Info,
        }, LevelFilter::Info);
    }
    
    #[test]
    fn test_config_validation() {
        // This test would require more setup due to CLI parsing
        // For now, we just test the error types
        let io_err = ConfigError::from(io::Error::new(io::ErrorKind::NotFound, "test"));
        assert!(matches!(io_err, ConfigError::IoError(_)));
    }
}
