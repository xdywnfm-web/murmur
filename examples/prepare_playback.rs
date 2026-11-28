fn main() -> anyhow::Result<()> {
    for mut transcript in murmur::library::list()? {
        match murmur::media::ensure_playback(&mut transcript) {
            Ok(path) => {
                murmur::library::save(&transcript)?;
                println!("{} -> {}", transcript.title, path.display());
            }
            Err(error) => println!("{}: {error}", transcript.title),
        }
    }
    Ok(())
}
