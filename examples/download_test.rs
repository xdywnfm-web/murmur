fn main() -> anyhow::Result<()> {
    let url = std::env::args().nth(1).expect("url");
    let path = murmur::downloader::download(&url, true, |progress, status| {
        eprintln!("{:>3.0}%  {}", progress * 100.0, status);
    })?;
    println!("{}", path.display());
    Ok(())
}
