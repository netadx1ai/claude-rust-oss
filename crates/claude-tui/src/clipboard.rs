//! Clipboard integration for copying/pasting text and images.
//!
//! Uses the `arboard` crate. Falls back gracefully in headless/SSH environments.

use anyhow::Result;

/// Copy the given text to the system clipboard.
pub fn copy_to_clipboard(text: &str) -> Result<()> {
    let mut clipboard = arboard::Clipboard::new()
        .map_err(|e| anyhow::anyhow!("clipboard unavailable: {}", e))?;
    clipboard
        .set_text(text.to_string())
        .map_err(|e| anyhow::anyhow!("failed to copy: {}", e))?;
    Ok(())
}

/// Read text from the system clipboard.
pub fn read_clipboard() -> Result<String> {
    let mut clipboard = arboard::Clipboard::new()
        .map_err(|e| anyhow::anyhow!("clipboard unavailable: {}", e))?;
    clipboard
        .get_text()
        .map_err(|e| anyhow::anyhow!("failed to read clipboard: {}", e))
}

/// Read an image from the system clipboard, returning raw RGBA bytes if present.
pub fn read_clipboard_image() -> Result<Option<Vec<u8>>> {
    let mut clipboard = arboard::Clipboard::new()?;
    match clipboard.get_image() {
        Ok(img) => {
            // arboard returns ImageData { width, height, bytes }
            // Return raw RGBA bytes for now.
            Ok(Some(img.bytes.into_owned()))
        }
        Err(_) => Ok(None), // No image in clipboard
    }
}
