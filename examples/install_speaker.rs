fn main() -> anyhow::Result<()> {
    let path = murmur::diarize::install_model(|progress, status| {
        eprintln!("{:>3.0}%  {}", progress * 100.0, status);
    })?;
    println!("{}", path.display());
    Ok(())
}
