# The LMXB format

LMXB is the binary XML that LEGO Minifigures Online stores many RDB resources in. Every rule
below was checked against all 1,808 LMXB resources in the client: decoding them and encoding the
result gives back the same bytes. The client's own XML sources, where the install still has them
(types 1010200, 1010202, 1010205), encode to exactly their LMXB copies (1010511, 1010500, 1010503)
with `--trim-text`.

All integers are little-endian.

## Layout

```
0   "LMXB"
4   u32 version = 1
8   header (16 bytes)          <- offsets below count from here (byte 8)
    node area
    attribute area
    string pool
```

Header, at offsets 0–15 from byte 8:

| Offset | Field |
|---|---|
| 0 | u32 start of the node area (always 16), which is also where the root nodes are |
| 4 | u32 end of the node area − 1 |
| 8 | u32 end of the attribute area − 1 |
| 12 | u32 number of root nodes |

The string pool runs from the end of the attribute area to the end of the file.

**Node** (16 bytes):

| Offset | Field |
|---|---|
| 0 | u32 offset of the children array (consecutive nodes) |
| 4 | u32 offset of the attribute list (consecutive records) |
| 8 | u32 offset of the name string |
| 12 | u16 child count |
| 14 | u16 attribute count |

- An element with no children has children offset **0**, and one with no attributes has
  attribute offset **0xFFFFFFFF**.
- A **text node** has both offsets 0xFFFFFFFF and both counts 0; its "name" is the text. For
  example, `<rotation>0 180 0</rotation>` is an element with one text child, `0 180 0`. Text can be
  empty (`<luacondition></luacondition>`, 2,944 of them), and that is not the same as
  `<luacondition/>`, which has no children.

**Attribute record** (8 bytes): u32 name offset, u32 value offset.

**Strings** are NUL-terminated bytes. They are effectively Latin-1: all of them are ASCII except
four `\xffFXblock` markers in the effect packages. `lmxb` maps each byte to the character with
that code point, so `\xff` is `ÿ`.

## How the writer lays things out

1. The root nodes come first, one after another.
2. Then, depth first: when a node is written, its children array is placed at the end of the node
   area, and then each child is written in turn.
3. Each element's attribute list goes in the attribute area in the same visiting order, but a list
   that already occurs anywhere in the area as a run of records is not written again. The match
   can be a whole earlier list, its head or its tail; for example `[value=5]` reuses the second
   record of an earlier `[level=1, value=5]`. The first such place is used.
4. Strings are pooled once each, in first-use order: a node's name, then each attribute's name and
   value.

Attributes keep their source order, which is not alphabetical (`name` comes before `ExternalID`
in the character state groups). No element in the client has two attributes with the same name.

## Merged resources

Several types exist as one resource per object and as one **merged** resource that holds them
all as consecutive roots: id 1 for 1010500, 1010501, 1010503, 1010505 and 1010511, and id 0 for
1010515 (all 2,522 effect packages, 5.7 MB). The client loads the merged copy first. Each root of a
merged resource carries the individual resource id in `ExternalID`.

## Containers

- `.rdbres` files in the install: u32 type, u32 id (the high bits are flags), u32 1, then the
  body. A few hold the bare body.
- The patch server's rdb-cache: `"IOz1"`, u32, then a zlib stream.
- `RDB/RDBHashIndex.bin`: `"RDHI"`, u32 version (7), u32 resource count, u32 type count, then
  per type: u32 type, u32 n, and n records of 47 bytes: u32 id, u32 size, u32 (unknown), the
  md5 of the uncompressed body, which names the file `RDB/<type>/<MD5>.rdbres`, u8 flags, and 18
  unknown bytes.
