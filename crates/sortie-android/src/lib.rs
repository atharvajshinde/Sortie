//! The entry point that SDL's Java side calls on Android (`android/`). Empty
//! on every other system.

// SDL calls a C function by its name, which safe Rust cannot offer.
#![allow(unsafe_code)]

#[cfg(target_os = "android")]
mod entry {
    use std::ffi::{CStr, c_char, c_int};
    use std::process::ExitCode;

    /// Runs the game with the options of `SortieActivity.getArguments`.
    ///
    /// # Safety
    ///
    /// `argv` must hold `argc` strings that end with a zero, as C's `main` gets.
    // SAFETY: no other library in the app has a function of this name.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn SDL_main(argc: c_int, argv: *const *const c_char) -> c_int {
        let count = usize::try_from(argc).unwrap_or(0);
        let options = (1..count).map(|i| {
            // SAFETY: `i` is below `argc`, and the caller promises that many
            // strings that end with a zero.
            unsafe { CStr::from_ptr(*argv.add(i)) }
                .to_string_lossy()
                .into_owned()
        });
        c_int::from(sortie_app::run(options.collect::<Vec<_>>()) != ExitCode::SUCCESS)
    }
}
