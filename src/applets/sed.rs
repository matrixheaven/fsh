//! Self-written GNU/POSIX-compatible `sed` applet (replaces `vendor/sed` + `fancy-regex`).
//! Operates directly on raw byte slices (`Vec<u8>`) via `regex::bytes::Regex` so non-UTF-8
//! encodings (such as GBK on Windows) pass through untouched without U+FFFD corruption.
//! Includes a compact zero-dependency backtracking matcher for patterns containing `\1..\9`.
use crate::applets::fs_ops::{same_dir_entry, StagedBackup};
use crate::applets::grep::{bre_to_ere, ere_to_rust};
use crate::path;
use crate::shell::Io;
use regex::bytes::{CaptureLocations, Regex as BytesRegex, RegexBuilder};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

mod regex_engine;
pub(crate) use regex_engine::*;
mod compile;
use compile::*;
mod execute;
use execute::*;
mod stream;
use stream::*;
mod substitute;
use substitute::*;
mod fast;
use fast::*;
mod cli;
pub(crate) use cli::*;
mod in_place;
use in_place::*;
