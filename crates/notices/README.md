# veyveytool-notices

The licences of everything inside the published binaries, as text in the binary:
`veyveytool licenses` and `veyveytool-setup --licenses` print it.

`mise run notices` writes the text to `target/notices.txt` from
[`about.toml`](../../about.toml) with
[cargo-about](https://github.com/EmbarkStudios/cargo-about), and adds the code
and data that didn't come as a crate. It fails on a licence that `about.toml`
doesn't list. The release build passes the file as `VEYVEYTOOL_NOTICES`.
