//! Lists what is said on the radio, for `scripts/radio_voices.py`: the file,
//! the voice and the words, with tabs between them.

use std::io::Write;
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut out = std::io::stdout().lock();
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/radio");
    let book = sortie_audio::radio::RadioBook::load(&dir)?;
    for (voice, words) in book.all() {
        let file = book.file(voice, &words);
        writeln!(out, "{}\t{}\t{words}", file.display(), voice.folder())?;
    }
    Ok(())
}
