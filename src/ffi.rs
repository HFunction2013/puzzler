//! C ABI for embedders such as the .NET GUI.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::time::Duration;

use crate::json;
use crate::parse;
use crate::solve;

/// `0`: at least one solution was found. `1`: the puzzle is invalid.
/// `2`: the puzzle is valid but has no solution. `-1`: unexpected failure.
#[repr(C)]
pub struct PuzzlerFfiResult {
    pub status: c_int,
    pub json: *mut c_char,
    pub error: *mut c_char,
}

fn into_c_string(value: String) -> *mut c_char {
    CString::new(value).unwrap_or_default().into_raw()
}

fn free_c_string(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }

    // Safety: the caller passes a pointer previously returned by this ABI.
    unsafe {
        let _ = CString::from_raw(ptr);
    }
}

#[no_mangle]
pub extern "C" fn puzzler_free_string(ptr: *mut c_char) {
    free_c_string(ptr);
}

#[no_mangle]
pub unsafe extern "C" fn puzzler_validate(yaml: *const c_char) -> PuzzlerFfiResult {
    if yaml.is_null() {
        return PuzzlerFfiResult {
            status: 1,
            json: std::ptr::null_mut(),
            error: into_c_string("puzzle YAML pointer is null".to_string()),
        };
    }

    let text = match CStr::from_ptr(yaml).to_str() {
        Ok(text) => text,
        Err(error) => {
            return PuzzlerFfiResult {
                status: 1,
                json: std::ptr::null_mut(),
                error: into_c_string(error.to_string()),
            };
        }
    };

    let parsed = match parse::parse_str(text) {
        Ok(parsed) => parsed,
        Err(error) => {
            return PuzzlerFfiResult {
                status: 1,
                json: std::ptr::null_mut(),
                error: into_c_string(error),
            };
        }
    };

    match parsed.puzzle.validate() {
        Ok(_) => PuzzlerFfiResult {
            status: 0,
            json: std::ptr::null_mut(),
            error: std::ptr::null_mut(),
        },
        Err(error) => PuzzlerFfiResult {
            status: 1,
            json: std::ptr::null_mut(),
            error: into_c_string(error),
        },
    }
}

#[no_mangle]
pub unsafe extern "C" fn puzzler_solve(
    yaml: *const c_char,
    max_solutions: u64,
    node_limit: u64,
    time_limit_secs: f64,
    dedupe: c_int,
    compress_json: c_int,
) -> PuzzlerFfiResult {
    if yaml.is_null() {
        return PuzzlerFfiResult {
            status: -1,
            json: std::ptr::null_mut(),
            error: into_c_string("puzzle YAML pointer is null".to_string()),
        };
    }

    let text = match CStr::from_ptr(yaml).to_str() {
        Ok(text) => text,
        Err(error) => {
            return PuzzlerFfiResult {
                status: -1,
                json: std::ptr::null_mut(),
                error: into_c_string(error.to_string()),
            };
        }
    };

    let parsed = match parse::parse_str(text) {
        Ok(parsed) => parsed,
        Err(error) => {
            return PuzzlerFfiResult {
                status: 1,
                json: std::ptr::null_mut(),
                error: into_c_string(error),
            };
        }
    };

    if let Err(error) = parsed.puzzle.validate() {
        return PuzzlerFfiResult {
            status: 1,
            json: std::ptr::null_mut(),
            error: into_c_string(error),
        };
    }

    let options = solve::SolveOptions {
        max_solutions: (max_solutions > 0).then_some(max_solutions as usize),
        node_limit: (node_limit > 0).then_some(node_limit),
        time_limit: (time_limit_secs > 0.0).then(|| Duration::from_secs_f64(time_limit_secs)),
        dedupe: dedupe != 0,
    };

    let result = solve::solve(&parsed.puzzle, &options);
    let report = json::build_report(&parsed.puzzle, &result);
    let json_text = match json::report_to_string(&report, compress_json != 0) {
        Ok(text) => text,
        Err(error) => {
            return PuzzlerFfiResult {
                status: -1,
                json: std::ptr::null_mut(),
                error: into_c_string(error.to_string()),
            };
        }
    };

    let status = if result.solutions.is_empty() { 2 } else { 0 };
    PuzzlerFfiResult {
        status,
        json: into_c_string(json_text),
        error: std::ptr::null_mut(),
    }
}

#[derive(serde::Deserialize)]
struct LockedInput {
    piece: String,
    /// Cells as `[column, row]`, matching the JSON report layout.
    cells: Vec<[usize; 2]>,
}

#[no_mangle]
pub unsafe extern "C" fn puzzler_solve_locked(
    yaml: *const c_char,
    locked_json: *const c_char,
    max_solutions: u64,
    node_limit: u64,
    time_limit_secs: f64,
    dedupe: c_int,
    compress_json: c_int,
) -> PuzzlerFfiResult {
    let text = match CStr::from_ptr(yaml).to_str() {
        Ok(text) => text,
        Err(error) => {
            return PuzzlerFfiResult {
                status: -1,
                json: std::ptr::null_mut(),
                error: into_c_string(error.to_string()),
            };
        }
    };

    let parsed = match parse::parse_str(text) {
        Ok(parsed) => parsed,
        Err(error) => {
            return PuzzlerFfiResult {
                status: 1,
                json: std::ptr::null_mut(),
                error: into_c_string(error),
            };
        }
    };

    if let Err(error) = parsed.puzzle.validate() {
        return PuzzlerFfiResult {
            status: 1,
            json: std::ptr::null_mut(),
            error: into_c_string(error),
        };
    }

    let locked_inputs: Vec<LockedInput> = match parse_locked(locked_json) {
        Ok(inputs) => inputs,
        Err(error) => {
            return PuzzlerFfiResult {
                status: -1,
                json: std::ptr::null_mut(),
                error: into_c_string(error),
            };
        }
    };

    let board_width = parsed.puzzle.board.width;
    let mut requests = Vec::with_capacity(locked_inputs.len());
    for entry in locked_inputs {
        let Some(piece_index) = parsed
            .puzzle
            .pieces
            .iter()
            .position(|piece| piece.id == entry.piece)
        else {
            return PuzzlerFfiResult {
                status: -1,
                json: std::ptr::null_mut(),
                error: into_c_string(format!("locked piece {} was not found", entry.piece)),
            };
        };
        let cells = entry
            .cells
            .iter()
            .map(|[col, row]| (*row as u32) * board_width as u32 + (*col as u32))
            .collect();
        requests.push(solve::LockedRequest { piece_index, cells });
    }

    let options = solve::SolveOptions {
        max_solutions: (max_solutions > 0).then_some(max_solutions as usize),
        node_limit: (node_limit > 0).then_some(node_limit),
        time_limit: (time_limit_secs > 0.0).then(|| Duration::from_secs_f64(time_limit_secs)),
        dedupe: dedupe != 0,
    };

    let result = match solve::solve_with_locked(&parsed.puzzle, &requests, &options) {
        Ok(result) => result,
        Err(error) => {
            return PuzzlerFfiResult {
                status: -1,
                json: std::ptr::null_mut(),
                error: into_c_string(error),
            };
        }
    };
    let report = json::build_report(&parsed.puzzle, &result);
    let json_text = match json::report_to_string(&report, compress_json != 0) {
        Ok(text) => text,
        Err(error) => {
            return PuzzlerFfiResult {
                status: -1,
                json: std::ptr::null_mut(),
                error: into_c_string(error.to_string()),
            };
        }
    };

    let status = if result.solutions.is_empty() { 2 } else { 0 };
    PuzzlerFfiResult {
        status,
        json: into_c_string(json_text),
        error: std::ptr::null_mut(),
    }
}

fn parse_locked(locked_json: *const c_char) -> Result<Vec<LockedInput>, String> {
    if locked_json.is_null() {
        return Ok(Vec::new());
    }
    let text = unsafe { CStr::from_ptr(locked_json) }
        .to_str()
        .map_err(|error| error.to_string())?;
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str(text).map_err(|error| error.to_string())
}
