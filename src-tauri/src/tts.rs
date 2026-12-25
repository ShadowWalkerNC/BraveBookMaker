//! Offline local voice synthesis via Windows built-in SAPI (`System.Speech`).
//!
//! Zero network calls, zero new crates, zero shell interpolation of user text:
//! text, output path, optional voice name, and rate are passed strictly via
//! temporary UTF-8 files and environment variables.

use crate::db::validate_audio_bytes;
use crate::richtext::{Block, parse_blocks};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OfflineVoice {
    pub name: String,
    pub culture: String,
    pub gender: String,
}

/// Convert canonical story text (`# Heading`, `**bold**`, `*italic*`) into clean
/// plain paragraphs suitable for offline speech synthesis.
pub fn story_to_spoken_text(raw: &str) -> String {
    let blocks = parse_blocks(raw);
    let mut paragraphs = Vec::with_capacity(blocks.len());
    for block in blocks {
        let runs = match block {
            Block::Heading(r) | Block::Paragraph(r) => r,
        };
        let mut line = String::new();
        for run in runs {
            line.push_str(&run.text);
        }
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            paragraphs.push(trimmed.to_string());
        }
    }
    paragraphs.join("\n\n")
}

#[cfg(windows)]
fn hidden_powershell() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden"])
        .creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(windows)]
pub fn list_offline_voices() -> Result<Vec<OfflineVoice>, String> {
    let script = r#"
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
  $voices = @($s.GetInstalledVoices() | Where-Object { $_.Enabled } | ForEach-Object {
    [PSCustomObject]@{
      name = $_.VoiceInfo.Name
      culture = $_.VoiceInfo.Culture.Name
      gender = $_.VoiceInfo.Gender.ToString()
    }
  })
  if ($voices.Count -eq 0) {
    Write-Output "[]"
  } else {
    $voices | ConvertTo-Json -Compress
  }
} finally {
  $s.Dispose()
}
"#;
    let output = hidden_powershell()
        .args(["-Command", script])
        .output()
        .map_err(|e| format!("Could not query offline Windows voices: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Could not list offline voices: {}", stderr.trim()));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return Ok(Vec::new());
    }
    // PowerShell ConvertTo-Json emits a JSON object (not array) when Count == 1.
    if trimmed.starts_with('{') {
        let one: OfflineVoice = serde_json::from_str(trimmed)
            .map_err(|e| format!("Could not parse offline voice list: {e}"))?;
        return Ok(vec![one]);
    }
    serde_json::from_str(trimmed).map_err(|e| format!("Could not parse offline voice list: {e}"))
}

#[cfg(not(windows))]
pub fn list_offline_voices() -> Result<Vec<OfflineVoice>, String> {
    Ok(Vec::new())
}

#[cfg(windows)]
#[cfg_attr(not(test), allow(dead_code))]
pub fn synthesize_to_wav(
    raw_text: &str,
    voice_name: Option<&str>,
    rate: i32,
    out_path: &Path,
) -> Result<(), String> {
    synthesize_to_wav_in_dir(raw_text, voice_name, rate, out_path, None)
}

#[cfg(windows)]
pub fn synthesize_to_wav_in_dir(
    raw_text: &str,
    voice_name: Option<&str>,
    rate: i32,
    out_path: &Path,
    scratch_dir: Option<&Path>,
) -> Result<(), String> {
    let spoken = story_to_spoken_text(raw_text);
    if spoken.trim().is_empty() {
        return Err("This page has no story text to narrate.".into());
    }
    let clamped_rate = rate.clamp(-4, 4);

    let temp_base = match scratch_dir {
        Some(dir) => dir.to_path_buf(),
        None => std::env::temp_dir(),
    };
    let text_file = temp_base.join(format!("pagemaster-tts-{}.txt", uuid::Uuid::new_v4()));
    fs::write(&text_file, spoken.as_bytes())
        .map_err(|e| format!("Could not prepare temporary narration text: {e}"))?;

    let script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$textPath = $env:PAGEMASTER_TTS_TEXT_FILE
$outPath = $env:PAGEMASTER_TTS_OUT_FILE
$voice = $env:PAGEMASTER_TTS_VOICE
$rate = [int]$env:PAGEMASTER_TTS_RATE
$text = [System.IO.File]::ReadAllText($textPath, [System.Text.Encoding]::UTF8)
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
  if (-not [string]::IsNullOrWhiteSpace($voice)) {
    $s.SelectVoice($voice)
  }
  $s.Rate = $rate
  $s.SetOutputToWaveFile($outPath)
  $s.Speak($text)
  $s.SetOutputToNull()
} finally {
  $s.Dispose()
}
"#;

    let mut cmd = hidden_powershell();
    cmd.args(["-Command", script])
        .env("PAGEMASTER_TTS_TEXT_FILE", &text_file)
        .env("PAGEMASTER_TTS_OUT_FILE", out_path)
        .env("PAGEMASTER_TTS_VOICE", voice_name.unwrap_or(""))
        .env("PAGEMASTER_TTS_RATE", clamped_rate.to_string());

    let output = cmd.output();
    let _ = fs::remove_file(&text_file);

    let output = output.map_err(|e| format!("Could not run offline voice synthesis: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let _ = fs::remove_file(out_path);
        return Err(format!("Offline voice synthesis failed: {}", stderr.trim()));
    }

    let wav_bytes =
        fs::read(out_path).map_err(|e| format!("Could not read synthesized audio file: {e}"))?;
    if let Err(e) = validate_audio_bytes(&wav_bytes) {
        let _ = fs::remove_file(out_path);
        return Err(e);
    }
    Ok(())
}

#[cfg(not(windows))]
#[cfg_attr(not(test), allow(dead_code))]
pub fn synthesize_to_wav(
    _raw_text: &str,
    _voice_name: Option<&str>,
    _rate: i32,
    _out_path: &Path,
) -> Result<(), String> {
    Err("Offline built-in voice synthesis is only available on Windows.".into())
}

#[cfg(not(windows))]
pub fn synthesize_to_wav_in_dir(
    _raw_text: &str,
    _voice_name: Option<&str>,
    _rate: i32,
    _out_path: &Path,
    _scratch_dir: Option<&Path>,
) -> Result<(), String> {
    Err("Offline built-in voice synthesis is only available on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn story_to_spoken_text_strips_markdown() {
        let raw = "# Night Sky\n\nThe **velvet** owl *flew* home.\n\nSweet dreams!";
        assert_eq!(
            story_to_spoken_text(raw),
            "Night Sky\n\nThe velvet owl flew home.\n\nSweet dreams!"
        );
    }

    #[cfg(windows)]
    #[test]
    fn list_offline_voices_returns_windows_voices() {
        let voices = list_offline_voices().expect("list voices");
        assert!(!voices.is_empty(), "expected at least one built-in Windows voice");
        assert!(voices.iter().all(|v| !v.name.is_empty()));
    }

    #[cfg(windows)]
    #[test]
    fn synthesizes_valid_wav_offline() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("sample.wav");
        synthesize_to_wav("# Hello\n**Brave** little fox.", None, 0, &out)
            .expect("synthesize wav");
        let bytes = fs::read(&out).unwrap();
        assert!(bytes.len() > 44);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        let (ext, mime) = validate_audio_bytes(&bytes).unwrap();
        assert_eq!(ext, "wav");
        assert_eq!(mime, "audio/wav");
    }
}
