# lyricflow-core

The engine behind [LyricFlow](https://github.com/Sibikrish3000/LyricFlow): it notices what is playing, finds its word-by-word lyrics, and keeps time.

- **Players:** the system's now-playing information (macOS, Linux MPRIS, Windows media controls).
- **Lyrics:** several public sources, cached on disk.
- **Extras:** romanization (Japanese, Korean, Cyrillic and Greek on your own computer) and translation.

```rust,no_run
# async fn demo() -> anyhow::Result<()> {
let engine = lyricflow_core::Engine::builder().start()?;
let mut state = engine.state();
while state.changed().await.is_ok() {
    let s = state.borrow_and_update().clone();
    println!("{:?}: {:?}", s.track, s.status);
}
# Ok(())
# }
```

To add your own lyric source, player or translator, implement `LyricSource`, `PlayerSource` or `Translator` and give it to the builder. See [`examples/custom_source.rs`](examples/custom_source.rs).

## Things to know

- Looking up lyrics sends the song's title and artist to the lyric services. Online romanization and translation send lyric lines, and are off until the user turns them on.
- The engine shares its settings and cache with the LyricFlow apps.
- The first Japanese lyrics download a dictionary (IPADIC).
- Building on macOS needs Apple's command line tools.

## License

GPL-3.0-only: a program that includes this crate must be distributed under a compatible licence. It contains code adapted from [Prism](https://github.com/Yigder/Prism) and [aeri](https://github.com/grapedjuice/aeri) (both GPL-3.0), [mediaremote-adapter](https://github.com/ungive/mediaremote-adapter) (BSD-3-Clause) and a UniDic word list (BSD-3-Clause).
