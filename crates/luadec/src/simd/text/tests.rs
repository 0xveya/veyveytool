use super::*;

#[test]
fn byte_scanners_match_scalar_across_edge_lengths() {
    for len in [0, 1, 7, 15, 16, 31, 32, 33, 63, 64, 65, 130] {
        let plain = "a".repeat(len);
        assert!(!contains_paren_or_brace(plain.as_bytes()));
        assert!(all_ident_tail(plain.as_bytes()));

        if len > 0 {
            let mut with_paren = plain.clone().into_bytes();
            with_paren[len - 1] = b'(';
            assert!(contains_paren_or_brace(&with_paren));
            assert!(!all_ident_tail(&with_paren));

            let mut with_brace = plain.clone().into_bytes();
            with_brace[len / 2] = b'{';
            assert!(contains_paren_or_brace(&with_brace));
        }
    }
}

#[test]
fn matching_and_split_args_match_scalar() {
    let cases = [
        "(GOAL_COMMON_Attack, 10, 3000, TARGET_ENE_0, DIST_Middle, 0)",
        "(\"a, ) b\", {1, 2, (3, 4)}, foo(bar, baz), 3005, \"closing ) inside quote\", end_arg)",
        &format!("({}, 3000, {})", "x".repeat(70), "y".repeat(70)),
    ];
    veyveytool_arena::scratch_small(|arena| {
        for case in cases {
            assert_eq!(
                find_matching_bracket(case.as_bytes()),
                find_matching_bracket_scalar(case.as_bytes(), 0, 0, false),
                "matching mismatch for {case}"
            );
            let inner = &case[1..case.len() - 1];
            let mut got = arena.vec::<&str>();
            let mut expected = arena.vec::<&str>();
            split_args_into(inner, &mut got);
            split_args_scalar(inner, 0, 0, 0, false, &mut expected);
            assert_eq!(got.as_slice(), expected.as_slice(), "split mismatch");
        }
    });
}

#[test]
fn collect_nonzero_matches_scalar_across_lengths() {
    veyveytool_arena::scratch_small(|arena| {
        for len in [0, 1, 7, 15, 16, 31, 32, 33, 63, 64, 65, 130] {
            let flags: Vec<u8> = (0..len)
                .map(|i| u8::from(i % 7 == 0 || i == len - 1))
                .collect();
            let mut got = arena.vec::<usize>();
            collect_nonzero_indices(&flags, &mut got);
            let expected: Vec<usize> = flags
                .iter()
                .enumerate()
                .filter_map(|(i, &f)| (f != 0).then_some(i))
                .collect();
            assert_eq!(got.as_slice(), expected.as_slice(), "len={len}");
        }
    });
}
