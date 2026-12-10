# veyveytool-params

PARAM tables and regulations: DSR's `GameParam.parambnd.dcx`, DS3's
`Data0.bdt` and Elden Ring's `regulation.bin` (AES-256-CBC, then DCX). Exposes
what hitboxes need: NpcParam behavior variations and display masks,
BehaviorParam references, AtkParam_Npc hit spheres/capsules and BulletParam
projectiles (with their attack, hit radius and, for Elden Ring, the bullets
they spawn on impact or along their path as a `bullet_tree`, each with its
flight: life, distance, speed, growth time, fan and pitch, interval, and the
element its attack deals). Layout,
regulation keys and field offsets follow SoulsFormats and DSAnimStudio
(GPL-3.0). Examples: `hits <dsr|ds3|er> <param file> <chr> <judge…>`, `bullets <regulation.bin> <bullet…>`.

Row tables are validated before use (rows after the row table, a non-zero
stride, a lone row ending at the first string), and a present table that fails
to parse is an error naming the file rather than a silently missing table.
