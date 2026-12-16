#[inline(always)]
fn utf8_char_width(first_byte: u8) -> usize {
    if first_byte < 0x80 {
        1
    } else if first_byte < 0xE0 {
        2
    } else if first_byte < 0xF0 {
        3
    } else {
        4
    }
}

/// Simple glob: `*` matches anything (including `/`), `?` one character.
/// Operates directly over UTF-8 byte slices with zero allocations.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let (mut pi, mut ti, mut star, mut mark) = (0usize, 0usize, None, 0usize);
    while ti < t.len() {
        if pi < p.len() {
            let pb = p[pi];
            if pb == b'*' {
                star = Some(pi);
                mark = ti;
                pi += 1;
                continue;
            }
            let tb = t[ti];
            if pb == b'?' {
                pi += 1;
                ti += utf8_char_width(tb);
                continue;
            }
            if pb < 0x80 && tb < 0x80 {
                if pb == tb {
                    pi += 1;
                    ti += 1;
                    continue;
                }
            } else {
                let pw = utf8_char_width(pb);
                let tw = utf8_char_width(tb);
                if pw == tw && p[pi..pi + pw] == t[ti..ti + tw] {
                    pi += pw;
                    ti += tw;
                    continue;
                }
            }
        }
        if let Some(s) = star {
            pi = s + 1;
            mark += utf8_char_width(t[mark]);
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}
