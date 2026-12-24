# Changelog

<!-- bureaucrate goes here -->

## [v0.4.4] 2026-12-23

### Added features

- Sizes of the generated types
- Packets a step leaves alone are passed on as bytes
- Upgraded schemas import their numbers
- Prove how much memory a decoder allocates
- Chunks pass where ids and outputs stay the same
- Hooks tell from the bytes that they change nothing
- Rules convert parts, drop, match tags and send several packets
- Ids in holders and sets have the types of their registries
- Registries name the metadata keys of entities
- Tags of a version and rules converting tag packets
- State a session keeps, which packets of every version change
- Entity metadata converts by the names of its keys

### Bugfixes

- Nested lists do not allocate for the same input twice
- A metadata loop has no more entries than keys

### Other changes

- refactor: Operations and typed calls instead of Rust code in the MIR
- refactor: Names of conversion functions don't depend on their order
- refactor: Drop remaining string builders

### Dependencies

- Updated `pds2-core` to 0.4.4
- Updated `pds2-specializer-bytes` to 0.3.4
- Updated `pds2-specializer-generic` to 0.3.4
- Updated `pds2-specializer-protodef` to 0.3.4

## [v0.4.3] 2026-12-23

### Added features

- Match and comparisons in migration rules
- Migration rules of nominal types
- Name the id fields of upgraded schemas
- Computed_field
- Join split fields of upgraded schemas
- Join packed fields and ids of other encodings
- Input requirements in default and view
- Registries and their migration rules
- Registry entries with properties and their states
- Registry entries with metadata
- Contents of registries the server sends
- Flattening step and data of registry entries
- Migration steps pass decoded packets on
- Names.pds can define the types it names
- Each registry loses its metadata in a step of its own
- Fields of aliased numbers can be named
- Ids are converted with their registry
- Names.pds can give default arms a payload
- Output and size requirements in default and view
- Natives for chunk data
- Names.pds can give fields another type
- Prove that the work of a decoder is linear
- Names.pds can name virtual fields

### Bugfixes

- A chunk can have too many sections

### Dependencies

- Updated `pds2-core` to 0.4.3
- Updated `pds2-specializer-bytes` to 0.3.3
- Updated `pds2-specializer-generic` to 0.3.3
- Updated `pds2-specializer-protodef` to 0.3.3

## [v0.4.2] 2026-12-22

### Added features

#### Codec ir

refactor: use codec ir for lean
refactor: view rust repr
refactor: use codec ir for rust
refactor: struct ir

### Other features

- Comparison operators
- Errors in pds core
- Auto ir

### Other changes

- refactor: Split emitters
- refactor: Deduplicate logic

### Dependencies

- Updated `pds2-core` to 0.4.2
- Updated `pds2-specializer-bytes` to 0.3.2
- Updated `pds2-specializer-generic` to 0.3.2
- Updated `pds2-specializer-protodef` to 0.3.2

## [v0.4.1] 2026-12-17

### Added features

- Backed IO

### Dependencies

- Updated `pds2-core` to 0.4.1
- Updated `pds2-specializer-bytes` to 0.3.1
- Updated `pds2-specializer-generic` to 0.3.1
- Updated `pds2-specializer-protodef` to 0.3.1

## [v0.4.0] 2026-12-17

### Breaking changes

- Repr/codec split

### Added features

- Repr/codec split

### Dependencies

- Updated `pds2-core` to 0.4.0
- Updated `pds2-specializer-bytes` to 0.3.0
- Updated `pds2-specializer-generic` to 0.3.0
- Updated `pds2-specializer-protodef` to 0.3.0

## [v0.3.5] 2026-12-17

### Added features

- Le scalars, fixed arrays

### Dependencies

- Updated `pds2-core` to 0.3.5
- Updated `pds2-specializer-bytes` to 0.2.5
- Updated `pds2-specializer-generic` to 0.2.5
- Updated `pds2-specializer-protodef` to 0.2.5

## [v0.3.4] 2026-12-16

### Added features

- Pattern match

### Dependencies

- Updated `pds2-core` to 0.3.4
- Updated `pds2-specializer-bytes` to 0.2.4
- Updated `pds2-specializer-generic` to 0.2.4
- Updated `pds2-specializer-protodef` to 0.2.4

## [v0.3.3] 2026-12-16

### Dependencies

- Updated `pds2-core` to 0.3.3
- Updated `pds2-specializer-bytes` to 0.2.3
- Updated `pds2-specializer-generic` to 0.2.3
- Updated `pds2-specializer-protodef` to 0.2.3

## [v0.3.2] 2026-12-16

### Dependencies

- Updated `pds2-core` to 0.3.2
- Updated `pds2-specializer-bytes` to 0.2.2
- Updated `pds2-specializer-generic` to 0.2.2
- Updated `pds2-specializer-protodef` to 0.2.2

## [v0.3.1] 2026-12-09

### Dependencies

- Updated `pds2-core` to 0.3.1
- Updated `pds2-specializer-bytes` to 0.2.1
- Updated `pds2-specializer-generic` to 0.2.1
- Updated `pds2-specializer-protodef` to 0.2.1

## [v0.3.0] 2026-12-09

### Breaking changes

- Import statement
- Namespace specializers and encodings by library
- Specializer functions in libraries, pds2-specializer-bits
- Test statement checked at compile time and generated as tests
- Demote test statement to custom def

### Added features

#### Test statement checked at compile time and generated as tests

Change-Id: Ie17ebf7d0ab38203af372bb5021a59336a6a6964
Signed-off-by: Yaroslav Bolyukin <iam@lach.pw>

feat: test expectations for failing codecs, @std/assert in TypeScript tests

### Other features

- Import statement
- Namespace specializers and encodings by library
- Specializer functions in libraries, pds2-specializer-bits
- Aliases forward use-site arguments, types and bodies

### Other changes

- refactor: Demote test statement to custom def

### Dependencies

- Updated `pds2-core` to 0.3.0
- Updated `pds2-specializer-bytes` to 0.2.0
- Updated `pds2-specializer-generic` to 0.2.0
- Updated `pds2-specializer-protodef` to 0.2.0

## [v0.2.2] 2026-12-05

### Dependencies

- Updated `pds2-core` to 0.2.2
- Updated `pds2-specializer-bytes` to 0.1.4
- Updated `pds2-specializer-generic` to 0.1.4
- Updated `pds2-specializer-protodef` to 0.1.4

## [v0.2.1] 2026-11-24

### Added features

- Pretty generated converter and natives
- Use import type for types

### Dependencies

- Updated `pds2-core` to 0.2.1
- Updated `pds2-specializer-bytes` to 0.1.3
- Updated `pds2-specializer-generic` to 0.1.3
- Updated `pds2-specializer-protodef` to 0.1.3

## [v0.2.0] 2026-11-24

### Breaking changes

- Packages + deduplication

### Added features

- Packages + deduplication

### Bugfixes

- EntityDelta upgrader

### Dependencies

- Updated `pds2-core` to 0.2.0
- Updated `pds2-specializer-bytes` to 0.1.2
- Updated `pds2-specializer-generic` to 0.1.2
- Updated `pds2-specializer-protodef` to 0.1.2

## [v0.1.1] 2026-11-22

### Other changes

- refactor: Switch to 2024 edition

### Dependencies

- Updated `pds2-core` to 0.1.1
- Updated `pds2-specializer-bytes` to 0.1.1
- Updated `pds2-specializer-generic` to 0.1.1
- Updated `pds2-specializer-protodef` to 0.1.1
