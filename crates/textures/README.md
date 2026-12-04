# veyveytool-textures

TPF texture packs (PC) and their DDS textures decoded to RGBA (BC1–BC7 via
`texture2ddecoder`, MIT/Apache-2.0, and uncompressed formats), picking the
first mip level under a size cap. Also reads Elden Ring MATBINs for a
material's albedo texture. TPF and MATBIN layouts follow SoulsFormats
(GPL-3.0). Example: `tpf_list <binder>`.
