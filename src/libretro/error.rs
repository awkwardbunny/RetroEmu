//! Comprehensive error handling for the Retro Emulator.
//! 
//! This module provides centralized error types and utilities for consistent
//! error handling throughout the application.

use std::fmt;
use std::io;
use log::info;
use thiserror::Error;

/// Main application error type that encompasses all possible errors.
#[derive(Error, Debug)]
pub enum EmulatorError {
    /// Configuration-related errors.
    #[error("Configuration error: {0}")]
    Config(String),
    
    /// I/O operation errors.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    
    /// Thread management errors.
    #[error("Thread error: {0}")]
    Thread(String),
    
    /// Display/rendering errors.
    #[error("Display error: {0}")]
    Display(String),
    
    /// CPU emulation errors.
    #[error("CPU error: {0}")]
    Cpu(String),
    
    /// Memory access errors.
    #[error("Memory error: {0}")]
    Memory(String),
    
    /// Disk/storage errors.
    #[error("Disk error: {0}")]
    Disk(String),
    
    /// Network communication errors.
    #[error("Network error: {0}")]
    Network(String),
    
    /// Validation errors.
    #[error("Validation error: {0}")]
    Validation(String),
    
    /// Resource allocation errors.
    #[error("Resource error: {0}")]
    Resource(String),
    
    /// External library errors.
    #[error("External library error: {0}")]
    External(String),

    /// Unknown or unexpected errors.
    #[error("Unknown error: {0}")]
    Unknown(String),
}

/// Result type alias for emulator operations.
pub type EmulatorResult<T> = Result<T, EmulatorError>;

/// Error context for providing additional information about errors.
#[derive(Debug, Clone)]
pub struct ErrorContext {
    pub operation: String,
    pub details: String,
    pub suggestion: Option<String>,
}

impl ErrorContext {
    /// Creates a new error context.
    pub fn new(operation: impl Into<String>, details: impl Into<String>) -> Self {
        Self {
            operation: operation.into(),
            details: details.into(),
            suggestion: None,
        }
    }
    
    /// Adds a suggestion for resolving the error.
    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }
}

/// Extension trait for adding context to errors.
pub trait ErrorContextExt<T> {
    /// Adds context to the error.
    fn with_context(self, context: ErrorContext) -> EmulatorResult<T>;
    
    /// Adds a simple context message.
    fn context(self, operation: impl Into<String>, details: impl Into<String>) -> EmulatorResult<T>;
}

impl<T> ErrorContextExt<T> for EmulatorResult<T> {
    fn with_context(self, context: ErrorContext) -> EmulatorResult<T> {
        self.map_err(|e| {
            let message = format!(
                "{} failed: {}. Details: {}",
                context.operation, e, context.details
            );
            
            if let Some(suggestion) = context.suggestion {
                EmulatorError::Unknown(format!("{}. Suggestion: {}", message, suggestion))
            } else {
                EmulatorError::Unknown(message)
            }
        })
    }
    
    fn context(self, operation: impl Into<String>, details: impl Into<String>) -> EmulatorResult<T> {
        self.with_context(ErrorContext::new(operation, details))
    }
}

/// Error recovery strategies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryStrategy {
    /// Retry the operation.
    Retry,
    /// Use a fallback value or behavior.
    Fallback,
    /// Skip the operation and continue.
    Skip,
    /// Abort the current operation.
    Abort,
    /// Request user intervention.
    UserInput,
}

/// Error recovery handler.
pub struct ErrorRecovery {
    pub strategy: RecoveryStrategy,
    pub max_retries: u32,
    pub current_retry: u32,
}

impl ErrorRecovery {
    /// Creates a new error recovery handler with retry strategy.
    pub fn retry(max_retries: u32) -> Self {
        Self {
            strategy: RecoveryStrategy::Retry,
            max_retries,
            current_retry: 0,
        }
    }
    
    /// Creates a new error recovery handler with fallback strategy.
    pub fn fallback() -> Self {
        Self {
            strategy: RecoveryStrategy::Fallback,
            max_retries: 0,
            current_retry: 0,
        }
    }
    
    /// Attempts to recover from an error.
    pub fn attempt_recovery<T, F>(&mut self, operation: F) -> EmulatorResult<T>
    where
        F: Fn() -> EmulatorResult<T>,
    {
        match self.strategy {
            RecoveryStrategy::Retry => {
                if self.current_retry < self.max_retries {
                    self.current_retry += 1;
                    info!("Retrying operation (attempt {}/{})", self.current_retry, self.max_retries);
                    operation()
                } else {
                    Err(EmulatorError::Resource("Maximum retry attempts exceeded".to_string()))
                }
            }
            RecoveryStrategy::Fallback => {
                // This would be implemented based on specific fallback logic
                Err(EmulatorError::Resource("Fallback strategy not implemented".to_string()))
            }
            RecoveryStrategy::Skip => {
                // Return a default value or continue without the operation
                Err(EmulatorError::Resource("Operation skipped".to_string()))
            }
            RecoveryStrategy::Abort => {
                Err(EmulatorError::Resource("Operation aborted".to_string()))
            }
            RecoveryStrategy::UserInput => {
                Err(EmulatorError::Resource("User intervention required".to_string()))
            }
        }
    }
}

/// Logging utilities for error tracking.
pub struct ErrorLogger;

impl ErrorLogger {
    /// Logs an error with appropriate severity.
    pub fn log_error(error: &EmulatorError) {
        match error {
            EmulatorError::Config(_) => log::error!("Configuration error: {}", error),
            EmulatorError::Io(_) => log::error!("I/O error: {}", error),
            EmulatorError::Thread(_) => log::error!("Thread error: {}", error),
            EmulatorError::Display(_) => log::error!("Display error: {}", error),
            EmulatorError::Cpu(_) => log::error!("CPU error: {}", error),
            EmulatorError::Memory(_) => log::error!("Memory error: {}", error),
            EmulatorError::Disk(_) => log::error!("Disk error: {}", error),
            EmulatorError::Network(_) => log::error!("Network error: {}", error),
            EmulatorError::Validation(_) => log::warn!("Validation error: {}", error),
            EmulatorError::Resource(_) => log::error!("Resource error: {}", error),
            EmulatorError::External(_) => log::error!("External library error: {}", error),
            EmulatorError::Unknown(_) => log::error!("Unknown error: {}", error),
        }
    }
    
    /// Logs an error with additional context.
    pub fn log_error_with_context(error: &EmulatorError, context: &ErrorContext) {
        log::error!(
            "Error in {}: {}. Context: {}",
            context.operation,
            error,
            context.details
        );
        
        if let Some(suggestion) = &context.suggestion {
            log::info!("Suggestion: {}", suggestion);
        }
    }
}

/// Validation utilities for error prevention.
pub struct Validation;

impl Validation {
    /// Validates that a value is within expected bounds.
    pub fn validate_range<T: PartialOrd + std::fmt::Display>(
        value: T,
        min: T,
        max: T,
        name: &str,
    ) -> EmulatorResult<T> {
        if value < min || value > max {
            Err(EmulatorError::Validation(format!(
                "{} value {} is out of range [{}, {}]",
                name, value, min, max
            )))
        } else {
            Ok(value)
        }
    }
    
    /// Validates that a path exists and is readable.
    pub fn validate_file_path(path: &std::path::Path) -> EmulatorResult<()> {
        if !path.exists() {
            return Err(EmulatorError::Io(io::Error::new(
                io::ErrorKind::NotFound,
                format!("File not found: {}", path.display()),
            )));
        }
        
        if !path.is_file() {
            return Err(EmulatorError::Validation(format!(
                "Path is not a file: {}",
                path.display()
            )));
        }
        
        Ok(())
    }
    
    /// Validates memory address bounds.
    pub fn validate_memory_address(address: u16, max_address: u16) -> EmulatorResult<u16> {
        Self::validate_range(address, 0, max_address, "Memory address")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    
    #[test]
    fn test_error_context() {
        let context = ErrorContext::new("load_config", "file not found")
            .with_suggestion("check file path");
        
        assert_eq!(context.operation, "load_config");
        assert_eq!(context.details, "file not found");
        assert_eq!(context.suggestion, Some("check file path".to_string()));
    }
    
    #[test]
    fn test_validation_range() {
        // Valid range
        assert!(Validation::validate_range(50, 0, 100, "test").is_ok());
        
        // Too low
        assert!(Validation::validate_range(-1, 0, 100, "test").is_err());
        
        // Too high
        assert!(Validation::validate_range(101, 0, 100, "test").is_err());
    }
    
    #[test]
    fn test_error_recovery_retry() {
        let mut recovery = ErrorRecovery::retry(3);
        
        // First attempt should succeed
        let result = recovery.attempt_recovery(|| Ok::<i32, EmulatorError>(42));
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), 42);
        
        // Subsequent attempts should fail after max retries
        let failing_op = || Err::<i32, EmulatorError>(EmulatorError::Unknown("test".to_string()));
        let result = recovery.attempt_recovery(failing_op);
        assert!(result.is_err());
    }
}