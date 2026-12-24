# mdx

Lightweight, thread-safe (`Send + Sync`), read-only MDict (`.mdx` / `.mdd`) v1.2 & v2.0 reader for Lexilo.

## Features
- MDict v1.2 and v2.0 `.mdx` + multi-volume `.mdd` (`.mdd`, `.1.mdd`, `.2.mdd`, ...)
- Encodings: UTF-8, UTF-16LE, GBK/GB18030, Big5 (via `encoding_rs`)
- Compression: None, LZO, Zlib/Deflate
- Key block index decryption (`Encrypted=2`, Simple XOR + RIPEMD-128)
- `StripKey`, `KeyCaseSensitive`, `@@@LINK=` redirect resolution, compact stylesheet expansion
- Lock-free positioned file I/O on Unix (`pread`) + LRU block caching
- Streaming HTML/CSS link rewriting via `lol_html`
