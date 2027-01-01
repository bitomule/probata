// implements: runtime
//! The id git gives a file's bytes, SHA-1 of `blob <length>`, a NUL byte and the bytes. Computing it
//! from what was read is what lets a cache trust an id: git's index says which content a file should
//! have, not which one was read.

pub(crate) fn id(bytes: &[u8]) -> String {
    let mut text = format!("blob {}\0", bytes.len()).into_bytes();
    text.extend_from_slice(bytes);
    let bits = text.len() as u64 * 8;
    text.push(0x80);
    text.resize((text.len() + 8).next_multiple_of(64), 0);
    let end = text.len();
    text[end - 8..].copy_from_slice(&bits.to_be_bytes());
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    for block in text.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (word, four) in w.iter_mut().zip(block.chunks_exact(4)) {
            *word = u32::from_be_bytes([four[0], four[1], four[2], four[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let next = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (total, part) in h.iter_mut().zip([a, b, c, d, e]) {
            *total = total.wrapping_add(part);
        }
    }
    h.iter().map(|part| format!("{part:08x}")).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_is_the_id_git_gives() {
        use std::io::Write as _;
        use std::process::{Command, Stdio};
        assert_eq!(super::id(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
        assert_eq!(super::id(b"hello\n"), "ce013625030ba8dba906f756967f9e9ca394464a");
        for length in [1, 44, 45, 46, 47, 48, 52, 53, 54, 55, 56, 109, 110, 5000] {
            let bytes = vec![b'a'; length];
            let mut git = crate::process::spawn(Command::new("git").args(["hash-object", "--stdin"]).stdin(Stdio::piped()).stdout(Stdio::piped())).unwrap();
            git.stdin.take().unwrap().write_all(&bytes).unwrap();
            let out = git.wait_with_output().unwrap();
            assert_eq!(super::id(&bytes), String::from_utf8_lossy(&out.stdout).trim(), "{length}");
        }
    }
}
