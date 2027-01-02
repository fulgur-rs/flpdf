# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.12.0](https://github.com/fulgur-rs/flpdf/compare/v0.11.0...v0.12.0) - 2027-01-02

### Other

- Strip CRs from qpdf's stderr in the overlong xref offset test
- Run the page-rebuild oracle probe against qpdf 12.4.4
- Ignore a job-JSON linearize after --qdf, and link the oracle into /usr/bin
- Drop the object-stream skip from the linearized part check
- Cover the 12.4.4 linearize-then-qdf parts, empty input names and malformed /ID
- Keep each appearance font merge step on its own statement
- Move the tests to the qpdf 12.4.4 oracle
- Port the qpdf 12.4.4 behaviour the qtest corpus does not pin
- Switch the qpdf oracle pin to 12.4.4
- Keep the traversal result check on an executed line
- Grow the stack in the AcroForm field traversal
- Move the form-field walk tests to qpdf 12.4.4's behaviour
- Port qpdf 12.4.4's form-field walks and AcroForm traversal
- End name/number tree iteration when the revisit stop clears the path
- Format the replace-input path test
- Keep the RC4 module's Mirrors line at the pinned qpdf 11.9.0
- Move the stream-length and empty RC4 key tests to qpdf 12.4.4's behaviour
- Cover the cloned cursor, create_new_file errors and the no-input temp name
- Test the qpdf 12.4.4 behaviour against recorded qpdf 12.4.4 output
- Port the qpdf 12.4.4 security fixes in reading, linearization checks and jobs
- Fix rustdoc warnings in the test_completion and helper get docs
- Test inspection of startxref failures with recovery suppressed
- Let inspection mode reconstruct after a startxref failure
- Test inspection mode against qpdf 12.4.3's test_driver 101 output
- Port qpdf 12.4.3 inspection mode
- Mark two closing braces that LLVM gives zero-count regions
- Read live generations only when an outline container needs one
- Route generated outline object streams to the first page under UseOutlines
- Re-measure the page-private allocation bounds after grouping by page
- Group other-page-private units by page once in the linearization plan
- Keep the lin_data qpdf correspondence on one line and regenerate the module doc index
- Rebuild the object-stream page fixture with a real content stream
- Mark the outline-items-only hint start as unreachable for coverage
- Cover the 12.4.3 linearization check and layout paths
- Mark the linearization plan's unreachable Lin fallbacks for coverage
- Move linearization tests to qpdf 12.4.3 layouts
- Lay out linearized files from qpdf 12.4.3 linearization categories
- Test the qpdf 12.4.3 linearization check and part dump
- Port qpdf 12.4.3 linearization categories and part assignment
- Test the Pipeline convenience writers and test_driver 62
- Add qpdf's Pipeline convenience writers and port test_driver 62
- Cover root-metadata lookups without a catalog and the first-Crypt stop
- Look up the catalog /Metadata silently when testing for root metadata
- Update tests for the qpdf 12.4.3 root-metadata and crypt-array rules
- Skip the null /Type lookup when testing for root metadata
- Treat only the catalog's /Metadata stream as cleartext metadata
- Keep one-element /FlateDecode filter arrays compressed like qpdf 12.4.3
- Format the --jpeg-quality port with rustfmt
- Test --jpeg-quality and image dimensions against qpdf 12.4.3
- Port qpdf 12.4.3 --jpeg-quality and image dimension handling
- Drop imports left unused by the completion test removal
- Test the qpdf 12.4.3 zopfli checks and completion scripts
- Port qpdf 12.4.3 zopfli checks and completion scripts
- Test the qpdf 12.4.3 /Annots cleanup and document it
- Move tests to the qpdf 12.4.3 annotation and /Pages warning behaviour
- Clean up /Annots on the repeated page copy like qpdf 12.4.3
- Port qpdf 12.4.3 annotation-copy, rotation and choice-list changes
- Test validator errors, dictionary destinations and sibling kids
- Leave a sibling name/number tree kid as qpdf finds it
- Move name/number tree tests to qpdf 12.4.3 behaviour
- Port qpdf 12.4.3 name/number tree validation
- Test the --remove-* options against qpdf 12.4.3 output
- Port qpdf 12.4.3 --remove-acroform/info/metadata/structure
- Parse each page input's ranges right after opening it
- Repair the page list before the --pages shared-resource check
- Format the page-input order changes
- Mark the preflight calls llvm-cov attributes to their delimiters
- Move verbose --pages expectations to qpdf 12.4.3
- Test the qpdf 12.4.3 page-input order
- Open --pages inputs in qpdf 12.4.3's order
- Move rotation tests to qpdf 12.4.3
- Port qpdf 12.4.3 --rotate angle handling
- Use the last page spec once when storing its --pages password
- Move argument tests to qpdf 12.4.3 checks
- Port qpdf 12.4.3 argument checks
- Mark fix-qdf's never-empty xref list branch
- Classify qdf_fix.rs and mark its deviation as pending
- Cover fix-qdf's object stream dictionary without a stream
- Add fix-qdf unit and CLI tests
- Move the fix-qdf tests to qpdf 12.4.3 results
- Port qpdf 12.4.3 fix-qdf line for line
- Merge pull request #2565 from fulgur-rs/claude/project-thread-ewisi4
- Merge pull request #2564 from fulgur-rs/chore/rust-1.101.0
- cover offset resolver delegation and integer token boundaries
- Pin the development toolchain to Rust 1.101.0
- Merge remote-tracking branch 'origin/main' into claude/project-thread-ewisi4
- Test the stream filter plan's non-stream rejection
- Cover the parser-object owner stub and mark the re-checked stream dictionary as unreachable
- Move tests to qpdf 12.4.3's empty-stream and dangling-reference output
- Port qpdf 12.4.3 Objects::getObjectForParser
- Port qpdf 12.4.3's empty-stream rule in the writer
- Cover a missing --global terminator, a late startxref past EOF, an unparsable xref stream and getRoot without a trailer
- Mark the --global and late-startxref warning-sink edges as untestable
- Read the late-startxref xref through its live window and keep its trailer
- Expect qpdf 12.4.3's linearization dictionary offset in tests
- Port qpdf 12.4.3 late-startxref xref recovery
- Port qpdf 12.4.3 global limits, linearization probe and xref stream caching
- Give the PNG oracle overflow case a row qpdf 12.4.3 rejects
- Note the writer probe branch that cannot run without an outer filter
- Cover the writer probe's qpdf 12.4.3 retry paths
- Move tests to qpdf 12.4.3 stream writing and xref filtering
- Port qpdf 12.4.3 stream writing and object-ID checks
- Give the xref-stream deterministic-ID fixture page a /Resources dictionary
- Give test pages a /Resources dictionary for the 12.4.3 repair
- Repair a leaf page without inherited /Resources like qpdf 12.4.3
- Drop an unneeded to_vec in the xref stream /Prev check
- Test the check's outline helper diagnostics and the once-only loop warning
- Add qpdf 12.4.3 check fixtures for outline loops
- Mark the whole unreachable negative-seek fallback as uncovered
- Move check tests to qpdf 12.4.3's no-pages error
- Follow qpdf 12.4.3 doCheck: document helpers and the no-pages error
- Follow qpdf 12.4.3 for a negative or non-integer /Prev
- Move /usr/bin/qpdf-gated tests to qpdf 12.4.3 output
- Cover more 12.4.3 recovery paths with qpdf 12.4.3 output
- Make the 12.4.3 insertXrefEntry port infallible
- Compare damaged inputs with qpdf 12.4.3's --check
- Fix the 12.4.3 recovery paths found by damaged-input tests
- Fix the Quality checks for the 12.4.3 xref and page tree ports
- Move page tree tests to qpdf 12.4.3's getAllPages
- Port qpdf 12.4.3's getAllPages
- Gate reconstruct_xref's catalog search on qpdf's parsed state
- Move tests to qpdf 12.4.3's xref reconstruction
- Port qpdf 12.4.3's reconstruct_xref
- Move more tests to qpdf 12.4.3's open-time page tree check
- Port qpdf 12.4.3's getRoot read and test_driver 73
- Give test fixtures a Catalog with a page tree, as qpdf 12.4.3 requires
- Check the page tree at the end of parsing like qpdf 12.4.3
- Prefix parser warnings with the caller's object description
- Port qpdf 12.4.3's xref stream validation and entry registration
- Merge branch 'claude/project-thread-ewisi4' into local/reconstruct-12
- Fix the Quality checks for the 12.4.3 parser port
- Fold qpdf's max_bad_count decrement into one condition
- Cover the 12.4.3 parser's recovery and limit paths
- Port qpdf 12.4.3's object parser error handling
- Keep self replacements and self-parented descriptions finite
- assert the target keeps the reference after either swap order
- cover reference type codes and reversed reference swaps
- Store object values in one slot like qpdf 12's QPDFObject
- compare the qpdf .out fixtures with normalized newlines
- cover the bit-stream overflow arm of the hint-table error mapping
- Fix the crashes on qpdf 12.4.3's bound-checks 5/6 and qpdf-json 113

## [0.11.0](https://github.com/fulgur-rs/flpdf/compare/v0.10.0...v0.11.0) - 2026-12-24

### Added

- *(cli)* [**breaking**] drop the rewrite subcommand; make replace_dict public (FLPDF-6, FLPDF-12)
- *(qutil)* expose QUtil time, hex, and encoding helpers (FLPDF-22)
- port qpdf's crypto provider (native default, optional OpenSSL)

### Fixed

- construct crypto implementations outside the registry lock
- *(cli)* derive the qpdf-style diagnostic prefix with QUtil::getWhoami
- *(page)* remove qpdf-less annotation refs API
- *(page)* remove qpdf-less rotate getter
- *(page)* match qpdf form helper dispatch
- *(page)* remove helper-wide page type gate
- *(page)* delegate untyped page helper targets
- *(page)* enumerate annotations without type gate
- *(page)* copy fallback boxes without the page type gate
- *(page)* read attributes without type gate
- *(outlines)* accept direct catalog roots
- *(job)* raise the input version floor before the encryption-status return
- *(job)* return no document for encryption status
- *(job)* propagate qpdf job errors to callers
- *(job)* start argv positional slots empty for each parse
- *(job)* layer JSON and argv initializers
- *(job)* require output for default jobs
- *(job)* honor JSON input for encryption status
- reserve stdout for attachment inspection
- validate v5 perms like qpdf
- match qpdf v5 encryption parameter lengths
- prefer owner key for V5 password recovery
- align linearization API with qpdf visibility
- match qpdf Windows negative seek text (flpdf-6ik2q.15)
- parse startxref with signed qpdf offsets
- match qpdf classic xref integer conversion
- retain warnings from failed classic xref parses
- match qpdf header search input semantics
- parse reconstructed trailers from live source
- stream xref reconstruction header tokens
- remove qpdf-less public stream construction
- match qpdf unparse error contract
- match qpdf direct traversal depth behavior
- match qpdf object replacement ownership boundary
- store real values as qpdf source text
- *(job)* preserve linearized stream retry behavior
- *(linearize)* filter page dictionaries by raw identity
- *(linearization)* match qpdf shared hint integers
- *(linearization)* preserve raw page identity in hint checks
- preserve raw page handles when flattening annotations
- *(acroform)* resolve appearance matrix components
- *(job)* match qpdf repeated page annotation copy
- *(reader)* match qpdf ObjStm header error offset
- preserve raw page identity on removal
- keep raw page handles in overlay route
- preserve raw page identity in extraction

### Other

- *(dct)* note that crates.io builds reject JPEGs with more than four components
- Merge pull request #2549 from fulgur-rs/claude/project-thread-s5dzwy
- rustfmt flate test
- *(tokenizer)* copy live name/word tokens out instead of taking the buffers
- *(reader)* cut per-object parse cost and reuse inflate codec
- Merge pull request #2547 from fulgur-rs/claude/project-thread-nnzose
- *(examples)* port qpdf-job, qpdfjob-remove-annotations and qpdfjob-save-attachment (FLPDF-55)
- *(examples)* port pdf-npages, pdf-custom-filter and pdf-create
- *(examples)* port pdf-invert-images
- port qpdf's set-form-values, attach-file and mod-info examples (FLPDF-54)
- port qpdf's pdf-overlay-page example (FLPDF-53)
- port qpdf's count-strings, parse-content, double-page-size, split-pages and filter-tokens examples (FLPDF-53)
- port qpdf's pdf-bookmarks and pdf-name-number-tree examples (FLPDF-54)
- *(api)* add qpdf doc aliases to drifted public names (FLPDF-24)
- *(cli)* drop dead route contracts and never-set top-level flag carriers
- Merge origin/main and follow the prefix-free public type names
- keep qpdf's own QPDFJob identifiers where comments cite qpdf
- cover PipelineError::into_string_lossy; mark unreachable rename-touched lines
- [**breaking**] drop qpdf prefixes from public type names
- normalize CRLF before scanning sources for crypto crate use
- mark crypto error arms the test environment cannot reach
- give the crypto modules qpdf correspondence classifications
- mark /ID regeneration error branches the provider cannot reach
- sweep each MD5 computation of a write for provider failures
- cover crypto provider failures on every MD5 path
- resolve before reading outside the object layer (FLPDF-25 follow-up)
- Merge remote-tracking branch 'origin/main' into claude/project-thread-50r94c
- strip Windows console CRs from the remaining qpdf stdout oracles
- compare --help=all logger bytes with qpdf stdout minus Windows CRs
- Cover renamed peek_* call sites in encryption state and linearized /ID
- Cover what_bytes and try_is_name with unit tests
- Make the public as_*/is_null accessors dereference like qpdf
- Add a JSON fuzz target and replay qpdf's fuzz corpora
- Route the qpdf-style CLI through QPDFJob and add QPDF::allow* checks
- sweep stale rows from the qpdf correspondence table
- Expose qpdf setFormFieldName live-handle API
- Expose qpdf addFormField on AcroFormDocumentHelper
- Expose qpdf removeFormFields on AcroFormDocumentHelper
- Expose qpdf fixCopiedAnnotations on AcroFormDocumentHelper
- Expose qpdf fixCopiedAnnotations on AcroFormDocumentHelper
- Preserve empty indirect Annots on repeated pages
- Match qpdf Tokenizer readToken default options
- Match qpdf JSON write default depth
- Expose qpdf dangling-reference preparation
- Match qpdf PDF version extension defaults
- Match qpdf FileSpec default arguments
- Match qpdf name and number tree defaults
- Test NeedAppearances warning sink failures
- Warn when setting NeedAppearances without AcroForm
- Match qpdf annotation warning order
- Match qpdf appearance state resolution order
- Map qpdf FormFieldObjectHelper setter defaults
- Map AnnotationObjectHelper appearance defaults
- Map PageDocumentHelper flatten defaults
- Cover ObjectHandle Form filtering default route
- Map ObjectHandle qpdf default arguments
- Avoid uncovered test error-propagation line
- Match qpdf same-document copyAnnotations default
- Match qpdf copyAnnotations identity default
- Map qpdf content helper default arguments
- Match qpdf annotation subtype filtering
- Match qpdf default transform and placement APIs
- Expose qpdf XObject selector callback
- Match qpdf page-box getter defaults
- Test indirect page helper handle identity
- Merge pull request #2496 from fulgur-rs/codex/flpdf-6ik2q-53-pagehelper-object-handle
- Expose page helper object handle
- Return typed annotation helpers from page helper
- Remove qpdf-less annotation alias
- Remove ObjectRef PageObjectHelper constructor
- Remove recursive XObject map APIs
- Remove qpdf-less get_resources alias
- Remove qpdf-less parsed content vector API
- Cover undersized geometry predicates
- Match qpdf geometry predicate scan order
- Keep matrix module mirror classification
- Unify page geometry on qpdf Rectangle
- Remove qpdf-less typed page box accessors
- Port qpdf resource pruning target order
- *(page)* cover internal Form target guard
- *(page)* record form target guard follow-up
- Merge pull request #2478 from fulgur-rs/codex/flpdf-6ik2q-34-inherited-depth
- Merge pull request #2476 from fulgur-rs/codex/flpdf-6ik2q-32-direct-catalog
- *(job)* normalize qpdf stdout line endings
- Merge pull request #2469 from fulgur-rs/codex/flpdf-6ik2q-25-attachment-reserve
- Match qpdf's reserved DCT marker diagnostic
- Decode qpdf-compatible two-component JPEG streams
- Match qpdf 11.9 TIFF predictor geometry wrap
- classify linearization test modules
- clarify linearization test API routes
- Merge pull request #2458 from fulgur-rs/codex/flpdf-6ik2q-15-startxref-signed-offset
- make qpdf seek error probes portable
- document unreachable xref header branch
- document unreachable xref conversion branches
- fix xref overflow regression lint
- cover classic xref integer overflow parity
- simplify classic xref error propagation
- Merge pull request #2453 from fulgur-rs/codex/flpdf-6ik2q-11-startxref-candidate
- make startxref candidate regression independent of qpdf availability
- Merge commit 'bd8bc3dc318601f1224d5052c905d7f49bc7dc05' into codex/flpdf-6ik2q-11-startxref-candidate
- cover trailer source test guards
- cover live trailer recovery failure paths
- cover xref recovery reader eof paths
- clarify valid Form fixture setup
- cover qpdf stream mutation call paths
- cover nonredundant page label deltas
- Merge pull request #2442 from fulgur-rs/codex/flpdf-6ik2q-5-direct-graph
- *(api)* [**breaking**] remove outline source_ref projection
- Merge pull request #2443 from fulgur-rs/codex/flpdf-3yn9-48-180-9-empty-run
- *(writer)* resolve encryption dictionary handles
- cover real conversion boundaries and refresh correspondence
- Merge pull request #2433 from fulgur-rs/codex/flpdf-6ik2q-2-remove-key
- *(cli)* run attachment output in one job
- Merge pull request #2432 from fulgur-rs/codex/flpdf-3yn9-48-180-5-no-pages-run
- Merge pull request #2431 from fulgur-rs/codex/flpdf-6ik2q-4-value-metadata
- *(copy)* normalize source route line endings
- *(copy)* cover stale generation reservation
- *(object-copy)* use resolving accessors
- *(job)* satisfy qpdf module classification policy
- *(job)* exercise content filter error pipeline
- *(job)* cover normalization error boundaries
- *(job)* cover normalization paths in the Job
- *(job)* cover linearized normalization lifecycle
- *(cli)* refresh single-job page route contracts
- *(job)* cover unified rewrite coalesce route
- *(cli)* run rewrite page extraction in one job
- *(job)* own linearized content normalization
- Merge pull request #2428 from fulgur-rs/codex/flpdf-ihyup-27-linearized-objstm-raw-page
- *(linearization)* simplify hint fixture helper
- *(linearization)* cover shared hint overflow boundary
- Merge pull request #2403 from fulgur-rs/codex/flpdf-ihyup-stream-provider-raw-callback
- Preserve raw QpdfObjGen stream provider identity
- *(page)* keep raw handles through annotation flattening
- Merge pull request #2398 from fulgur-rs/fix/flpdf-ihyup-21-split-page-raw-handles
- *(acroform)* use resolving object accessors
- *(acroform)* cover indirect appearance matrix values
- *(signatures)* use resolving accessors
- *(cli)* route encryption status through QPDFJob
- Merge pull request #2391 from fulgur-rs/test/flpdf-2xwgb-measurement-gates
- verify xref handoff allocation counter
- *(perf)* measure linearization route ownership costs
- update ObjStm route symbol after pairing tokens
- page helpers insert pages by raw handles
- cover overlay raw-handle error paths
- fix private page_refs rustdoc link
- retire public page_refs projection
- cover pipeline error branches
- Exclude workspace route tests from crate package
- Add README release setup link
- *(fuzz)* cover incremental xref chains

## [0.10.0](https://github.com/fulgur-rs/flpdf/compare/v0.9.0...v0.10.0) - 2026-09-27

### Added

- expose qpdf raw object generation identity

### Fixed

- reject foreign page owners during rotation flattening
- preserve AcroForm pruning warning and depth behavior
- preserve raw page identity in AcroForm field pruning
- require a PDF owner for rotation flattening
- preserve raw page handles in rotation flattening (flpdf-ihyup.15)
- preserve raw pages in AcroForm appearance generation
- preserve raw page handles in AcroForm JSON
- *(cli)* preserve qpdf overlay Fx0 stream length in JSON
- keep PCLm page seeds on raw handles
- follow qpdf short hex-key provider fallback
- *(flatten)* propagate the getRoot failure from the AcroForm tail
- return raw qpdf handles from page list

### Other

- cover AcroForm warning and depth branches
- cover scalar AcroForm parent warnings
- pin qpdf repair error code classifications
- Test zero-identity outline destination bucket
- Preserve raw page identity in JSON outlines
- add summary to writer emission test module
- move writer emission tests to writer module
- *(linearization)* guard reachable scan count
- *(pclm)* retain qpdf failure diagnostics
- *(pclm)* keep qpdf oracle coverage precise

## [0.9.0](https://github.com/fulgur-rs/flpdf/compare/v0.8.0...v0.9.0) - 2026-09-25

### Fixed

- *(json)* count raw page handles for page labels
- *(job)* parse checked pages from raw handles
- *(writer)* keep special stream identity raw
- *(qdf)* preserve resumed ObjStm at EOF
- *(qdf)* detect xref before stream object endobj
- *(qdf)* bound a post-tail holder at its integer line
- *(qdf)* keep repairing a post-tail holder without endobj
- *(qdf)* resume scanning after tail length holders
- *(qdf-fix)* find positional holders after xref
- *(qdf-fix)* accept empty object tables
- *(qdf)* check holder integer before successor body
- *(qdf)* count ignore_newline from endstream
- *(linearization)* reject unsupported hint signatures
- *(qdf)* preserve st_after_stream tail behavior
- *(qdf)* use positional stream length holders
- *(json)* use unparse keys for v1 object maps
- *(xref)* preserve default-row warning context
- *(json)* emit pages opener before traversal
- *(json)* preserve raw qpdf exception text
- *(xref)* defer default object-zero warning
- *(pages)* route page_refs through qpdf repair
- *(encryption)* match qpdf missing crypt filter warning
- *(cli)* match qpdf partial-open warning status
- *(reader)* retain indirect encryption error context
- *(reader)* validate encryption before authentication
- *(xref)* keep cross-line lookahead in the live recovery scan
- *(xref)* allow guarded candidate reentry before trailer
- *(xref)* share owner reconstruction route
- *(xref)* keep recovery state on resolver owner
- *(xref)* arm reconstruction guard before scan
- retain primary cache for multi-source page jobs

### Other

- *(writer)* match raw identity acceptance fixture
- *(writer)* document unreachable direct page guard
- mark qpdf-less depth caps
- mark direct form-field cycle deviation
- align getter diagnostics with qpdf names
- preserve qpdf form getter names
- use qpdf-shaped form field lookup
- cover optional-content page-operation parity
- *(pdfa)* cover qpdf preservation graphs
- *(writer)* cover cleartext metadata rewrite parity
- *(linearization)* cover relinearize gc goldens
- *(linearization)* assert stream probes across passes
- *(annotation)* make helper handle-only
- *(qdf-fix)* cover missing xref path
- *(linearization)* assert hint error without unreachable panic
- *(qdf)* drop the obsolete missing-holder error promise
- *(xref)* separate warning formatting from delivery
- *(pages)* assert the qpdf direct-null error
- *(linearization)* skip the encrypted differential without qpdf
- *(linearization)* assert writer-owned length tracking
- *(linearization)* compare encrypted AES output with qpdf
- *(linearization)* reuse writer emission state
- *(writer)* verify indirect content holder resolution
- *(writer)* use resolving accessors in content body
- *(xref)* cover stale partial loader rows after repair
- *(xref)* cover owner registration boundaries
- normalize page merge source line endings
- use checkout-relative page helper fixture

## [0.8.0](https://github.com/fulgur-rs/flpdf/compare/v0.7.0...v0.8.0) - 2026-09-22

### Fixed

- *(json)* drop the dictionary key for an object-number-zero value like qpdf
- *(writer)* stop double-charging the content probe's own root
- *(object-handle,writer)* bound the content-emit and direct-graph walkers
- *(linearize)* floor the linearized writer from the clamped source extension level
- *(writer)* take the write path's extension level through get_extension_level
- *(pdf)* migrate hand-written adobe_extension_level() callers to get_extension_level
- *(job)* match the "." shorthand on raw bytes too
- *(job)* key --pages source dedup on raw path bytes, matching qpdf
- *(pages)* reserve qpdf's orphaned indirect /Fields array before counting
- *(writer)* remember that encryption generated an ID before normalization
- *(writer)* defer the static-ID deterministic-ID/encryption error past getObjectCount
- *(job)* correct misleading split-pages writer-config comment; add per-chunk password warning regression test
- *(object-handle)* drop the redundant !succeeded check in pipe_content_streams
- *(reader)* flush the shared cursor on a trailing-token read failure
- *(qutil)* keep the errno wording that ErrorKind cannot distinguish
- *(qutil)* unify qpdf-strerror wording into one canonical mapper
- *(cli)* stop double-expanding @file in the --job-json-file preflight
- *(job)* write the partial xref entry prefix before the type-zero error

### Other

- Merge pull request #2282 from fulgur-rs/test/flpdf-5ktpf-alias-default-type-argument
- *(route-hygiene)* keep alias cycle detection path-local
- *(route-hygiene)* pin the fallback for a default inside a component
- *(route-hygiene)* read an alias parameter's default at the use site
- Merge pull request #2278 from fulgur-rs/refactor/flpdf-ysg35-route-hygiene-guard-scope
- *(route-hygiene)* treat block comments as attribute trivia too
- *(route-hygiene)* decide the alias fallback per component
- *(route-hygiene)* skip trailing attribute comments and follow tuple aliases
- *(route-hygiene)* resolve type aliases and take attribute extents from syn
- Merge pull request #2273 from fulgur-rs/refactor/flpdf-kuaqn-standard-dead-code-audit
- Merge pull request #2272 from fulgur-rs/refactor/flpdf-dsti-encryption-dead-code-audit
- *(route-hygiene)* normalize raw fields and skip wrapped attributes
- *(route-hygiene)* handle rest patterns and raw identifiers
- *(route-hygiene)* close the destructuring and duplicate-marker bypasses
- *(route-hygiene)* key each exclusion marker to the binding it names
- *(route-hygiene)* report a field whose item kind the scan does not name
- *(route-hygiene)* find dead Pdf carriers structurally, not by literal
- share one newline normalizer and pin literal EOL expectations
- *(writer)* rename write_child* to unparse_child*
- *(writer)* drop the two unreferenced EncryptedStringEmitter helpers
- *(writer)* name the emission entry points after qpdf's unparseObject
- *(linearization)* measure the perf guards instead of matching source text
- *(encryption)* reuse the XOR-key buffer across RC4 19/20-pass loops
- *(acroform)* fix drifted QPDFAcroFormDocumentHelper.cc citations
- *(encryption)* pin short /O and /U donors through copy-encryption
- Merge pull request #2260 from fulgur-rs/fix/flpdf-nog2a-dict-child-object-zero-null-gate
- Merge pull request #2259 from fulgur-rs/fix/flpdf-qs1cl-content-emit-unparse-resolved-shallow-copy-cycle-guards
- Merge pull request #2257 from fulgur-rs/test/flpdf-w41i-trailer-info-inheritance
- *(trailer)* pin /Producer and the direct /Info promotion route
- *(trailer)* pin the primary-only rule for merged /Info
- *(trailer)* pin /Info inheritance across the page-assembly primitives
- *(pages)* guard the final-page removal path's raw removed set
- *(pages)* drop RebuildResult::removed_pages ObjectRef projection
- *(check)* cover the second get_extension_level error arm
- Merge pull request #2248 from fulgur-rs/fix/flpdf-6z22-source-dedup-raw-bytes
- Merge pull request #2244 from fulgur-rs/fix/flpdf-3o3f-pdfversion-i32-overflow
- Merge pull request #2242 from fulgur-rs/fix/flpdf-ehl7u-hex-key-length-validation
- *(encryption)* say the exit-code pairings vary by input, not just by build
- narrow the aes128_object_key deviation's exit-code claim to --check
- Merge pull request #2239 from fulgur-rs/fix/flpdf-43qyq-update-from-json-open-error
- Merge pull request #2238 from fulgur-rs/fix/flpdf-dgei4-password-file-open-error-format
- Merge pull request #2237 from fulgur-rs/fix/flpdf-cj7vk-item-doc-summaries-qpdf-subject
- stop two more summaries from promising more than the code does
- correct three rewritten summaries that overstated their items
- rewrite public item-doc summaries around flpdf responsibilities
- Merge pull request #2230 from fulgur-rs/fix/flpdf-8yho0-uncompressed-after-compressed-err-loss
- Merge pull request #2229 from fulgur-rs/fix/flpdf-wii9o-3yn9-48-211-strerror-consolidation
- *(page-split)* reattach QPDFJob.cc:340-345 to the clause it documents
- restore two lost qpdf cross-region citations from #2057
- *(page-plan)* mark --pages zero-page libstdc++ leak as qpdf-deviation
- *(xref)* remove the classic-trailer diagnostics forwarding no-op
- *(xref)* remove unreachable classic-trailer reconstruction handoff
- Merge pull request #2217 from fulgur-rs/fix/flpdf-ip497-argfile-double-expansion
- Merge pull request #2214 from fulgur-rs/cleanup/flpdf-c4kwf-annotation-transform-result
- Merge pull request #2213 from fulgur-rs/fix/flpdf-v923z-show-xref-partial-line
- Merge pull request #2210 from fulgur-rs/b194-json-pages-cutover-impl
- give the JSON page route the create-stage job configuration
- cut over JSON page selection to QPDFJob::create_qpdf (flpdf-3yn9.48.194, E-10)
- write-through attempt_recovery via CanonicalTrailerOwner (flpdf-3yn9.48.176, B26)
- port stopOnError invariants for page-private and pages-tree checks (flpdf-rbyc6, :1232, :1283)

## [0.7.0](https://github.com/fulgur-rs/flpdf/compare/v0.6.0...v0.7.0) - 2026-09-19

### Added

- *(job)* expose image config setters for json layering
- *(xref)* add load_xref_state_through_canonical_owner primitive

### Fixed

- *(xref)* keep undelivered warnings pending when the sink fails
- *(xref)* unify insertReconstructedXrefEntry guard/insert/suppress (B20)
- *(pages)* promote direct kids in forward order like qpdf
- *(pages)* keep non-dictionary /Kids leaves in the page walk like qpdf
- *(xref)* apply the reconstruction free-row filter on every recovery handoff
- *(cli)* layer image options after job JSON
- *(writer)* capture PCLm Generate ObjStm membership during setup
- *(writer)* retain clippy-clean xref callback ownership
- *(job)* restore the qpdf same-file usage message's trailing word
- *(linearization)* resolve an indirect stream dictionary before the live walk
- *(job)* restart lifecycle state and classify argv callback failures
- select the crypto provider registry per target
- preserve raw argv bytes across job diagnostics
- preserve raw argv diagnostic bytes
- preserve raw argv diagnostic bytes
- match qpdf completion and crypto provider semantics
- defer JSON crypto checks and honor provider environment
- complete qpdf help and JSON callback parity
- isolate JSON R2 permissions from R3 state
- mirror generated qpdf help and R2 state
- preserve inherited R2 JSON permissions
- preserve AES across JSON encryption groups
- complete qpdf argv help and encryption defaults
- satisfy help registry clippy checks
- align raw argv help and JSON encryption state
- finish raw argv qpdf configuration parity
- satisfy clippy for inherited encryption state
- align raw argv final qpdf semantics
- *(writer)* keep object-zero children off the direct-scalar fast path
- *(writer)* preserve encryption callback in scalar fast path
- *(resolver)* drop the spent read buffer before the fallible refill
- *(resolver)* flush the live input after a trailing-token error too
- flush live input after header errors
- open ordinary output before writer validation
- *(qtest)* isolate concurrent logger captures
- *(logger)* key error captures by thread instead of one slot
- scope qtest default error captures by thread
- preserve canonical trailer value descriptions
- align linearization diagnostic state
- *(linearization)* read the permanent /ID through the live trailer
- preserve qpdf accessor warning chains
- *(writer)* treat a null trailer /Size as absent in both serializers
- preserve missing trailer size key
- *(reader)* gate every offset read, not just the type-1 and raw-xref ones
- *(reader)* keep a nested resolution's value instead of overwriting it
- *(linearize)* write /Size in the first-page trailer only when the input has it
- *(linearize)* rank preserved plain Part-9 objects by their folded category
- *(linearize)* follow qpdf's zero default for a dangling ObjStm /Extends
- preserve linearized ObjStm extends
- *(flate)* bound the initialized-output view to its buffer
- *(flate)* report zlib's detail text on the default inflate backend
- *(writer)* bound ObjStm visited storage
- *(logger)* avoid buffered partial lines in default logger
- *(logger)* bound line-buffered stdout writes
- stop linearization on shared first page
- align JSON object generations with qpdf
- *(check)* reject unfilterable page content streams
- *(job)* let a page-selection usage error reach the CLI's usage exit
- *(cli)* keep --json's implicit output across a later partial job JSON
- *(cli)* preserve job-json argv ordering
- *(linearization)* keep the part-9 head group in source order
- *(linearization)* pick the greatest qualifying container predecessor
- *(linearization)* promote only page-tree-only objects to the part-9 head
- *(linearization)* keep the page tree at the head of part 9
- *(linearization)* anchor generated ObjStm containers by route
- sync the writer flag at the job-JSON copy-encryption sites
- keep donor credentials when a later mode owns the output

### Other

- Keep B25 mixed: the guard is armed after the scan, not before it
- write-through reconstructed_xref via CanonicalTrailerOwner (flpdf-3yn9.48.176, B25)
- Merge pull request #2201 from fulgur-rs/mixed/flpdf-3yn9-48-206
- Merge pull request #2200 from fulgur-rs/mixed/flpdf-3yn9-48-205
- Merge pull request #2199 from fulgur-rs/mixed/flpdf-3yn9-48-204
- keep the audit out of published rustdoc and fix the shifted citations
- Merge remote-tracking branch 'origin/main' into HEAD
- correct the B27 audit to what the code actually does
- *(xref)* drop internal issue-ID reference from published module doc
- *(xref)* record B27 repair_diagnostics buffer as (B), not (C)
- Merge remote-tracking branch 'origin/main' into HEAD
- allowlist the wrapper's calls instead of banning accessors
- count conversions, and track helper and parameter provenance
- cover async blocks, destructuring shadows, and the constructor's inputs
- fix the shadowing false positive and four traversal gaps
- gate attributed expressions at any depth, and fix the cited test name
- judge only the wrapper the contract is about
- Merge remote-tracking branch 'origin/main' into HEAD
- match forbidden calls, and scope helper bindings per function
- check the delegated call's shape and normalize raw identifiers
- Merge remote-tracking branch 'origin/main' into HEAD
- close four more gaps in the route contract's traversal
- Merge remote-tracking branch 'origin/main' into HEAD
- Merge pull request #2183 from fulgur-rs/mixed/flpdf-3yn9-48-189
- Merge pull request #2180 from fulgur-rs/mixed/flpdf-3yn9-48-187
- Merge pull request #2186 from fulgur-rs/mixed/flpdf-3yn9-48-193
- describe the linearized normalize set as the raw set it is
- Merge remote-tracking branch 'origin/main' into HEAD
- Merge pull request #2181 from fulgur-rs/mixed/flpdf-3yn9-48-183
- Merge pull request #2177 from fulgur-rs/mixed/flpdf-3yn9-48-188
- Merge pull request #2182 from fulgur-rs/mixed/flpdf-3yn9-48-182
- Merge main into the branch for #2182
- mark the last uncovered line in the moved qpdf-key oracle test
- fix cov:ignore marker false-positive in explanatory prose
- mark genuinely uncovered lines in the moved JSON tests
- narrow QPDFJob::write_json(_with_version) to pub(crate)
- Merge pull request #2171 from fulgur-rs/mixed/flpdf-3yn9-48-168
- Merge pull request #2170 from fulgur-rs/mixed/flpdf-3yn9-48-167
- Merge main into the branch for #2170
- unify plain writer ObjStm exclusion into filter_objstm_batches_for_output (D23)
- remove Endpoint/PageRangeEntry/Parity pub debt (E-15)
- Merge pull request #2159 from fulgur-rs/mixed/flpdf-6j90n-current
- Merge pull request #2158 from fulgur-rs/mixed/flpdf-b0cjh-current
- Merge main into the nondict-leaf branch, keeping both oracle fixtures
- Merge pull request #2156 from fulgur-rs/flpdf-3yn9.48.160-page-refs-leaf
- *(pages)* cover a direct /Kids-bearing kid in the page walk
- Merge pull request #2151 from fulgur-rs/mixed/flpdf-ihyup-2-current
- *(pages)* satisfy strict lint for coverage probe
- *(pages)* keep coverage mapping on live frame call
- *(pages)* cover live handle boundary branches
- *(pages)* retain repaired page handles through optimization
- Merge pull request #2140 from fulgur-rs/flpdf-3yn9.48.164-cutover
- *(object)* route string callers through asString
- Merge pull request #2138 from fulgur-rs/perf/flpdf-xom94
- document linearization coverage attribution
- *(writer)* retain raw content identities in linearization snapshot
- *(writer)* reuse special-stream setup in linearized planning
- Merge pull request #2132 from fulgur-rs/perf/flpdf-ymuj-67
- *(writer)* mark D14 pass1 callback boundary
- *(writer)* cover D14 trailer branches
- *(writer)* share linearized second trailer owner
- *(writer)* normalize coverage markers
- *(writer)* cover linearized xref edge branches
- *(writer)* keep xref row encoding allocation-free
- *(writer)* share classic xref rows with linearized route
- *(xref)* [**breaking**] remove the owner-less bootstrap xref parser
- *(xref)* move loader tests onto the canonical owner primitive
- Merge pull request #2128 from fulgur-rs/flpdf-3yn9.48.150.1-outfilename-lifecycle
- port qpdf's mutable m->outfilename lifecycle and add creates_output()
- *(writer)* avoid linearized stream dictionary snapshots
- Merge pull request #2125 from fulgur-rs/perf/flpdf-ymuj-63
- Merge pull request #2124 from fulgur-rs/flpdf-3yn9.48.152-livequeue-seed
- Merge pull request #2123 from fulgur-rs/perf/flpdf-ymuj-62-followup
- *(linearization)* walk plan containers without snapshots
- *(linearization)* stream mapped containers and object headers
- *(linearization)* avoid missing-type context snapshots
- cover dictionary traversal warning boundaries
- *(linearization)* emit fixed xref rows without format allocations
- *(linearization)* avoid context snapshots for page probes
- *(linearization)* reuse visible child handles
- *(linearization)* avoid dictionary map snapshots in null walk
- Merge pull request #2118 from fulgur-rs/flpdf-3yn9.48.151.1-canonical-owner-primitive
- exclude impossible copyright asset fallback
- cover completion environment conversion
- satisfy argv clippy checks
- keep argv coverage helper minimal
- cover argv diagnostics branches
- follow argv program name in diagnostics
- tolerate platform crypto provider lists
- cover help provider and generated table paths
- cover generated help fallback boundary
- keep generated qpdf help outside source coverage
- format inherited encryption test
- cover inherited job JSON encryption settings
- document remaining coverage mappings
- cover raw argv help and JSON slot boundaries
- document llvm coverage mapping for argv diagnostics
- cover remaining raw argv config branches
- cover persistent AES encryption defaults
- keep invalid byte pathname cases on Linux
- normalize cross-platform text output
- limit invalid byte filenames to Linux
- compile raw argv coverage on every Unix host
- complete qpdf job raw argv boundary
- *(writer)* exercise the string callback in the object-zero regression
- Revert "perf(linearization): avoid duplicate production page preparation"
- *(linearization)* avoid duplicate production page preparation
- reuse the exercised string callback
- cover warning-context and signature fallbacks
- cover resolved and scalar writer branches
- reduce writer and linearization traversal overhead
- Merge pull request #2110 from fulgur-rs/fix/flpdf-msrut-linearize-direct-root
- Merge pull request #2108 from fulgur-rs/fix/flpdf-3yn9-48-144-page-write
- Merge pull request #2102 from fulgur-rs/fix/flpdf-p570e-linearization-id-warning-count
- Merge pull request #2103 from fulgur-rs/fix/flpdf-3yn9-48-142-split-write
- *(logger)* cover nested capture restoration
- Merge remote-tracking branch 'origin/main' into HEAD
- *(logger)* mark the thread-scoped error overlay as a qpdf deviation
- Merge pull request #2096 from fulgur-rs/fix/flpdf-svhr3-linearization-plan-order
- Merge pull request #2095 from fulgur-rs/perf/flpdf-ymuj-52
- Merge pull request #2089 from fulgur-rs/fix/flpdf-q2nka-linearize-stream-probe
- Merge pull request #2088 from fulgur-rs/perf/flpdf-ymuj-51
- *(object)* guard the indirect filter in every teardown-child arm
- Merge pull request #2085 from fulgur-rs/fix/flpdf-5jcwv-trailer-size
- Merge origin/main into fix/flpdf-64dx9-persistent-loop-null
- Merge pull request #2079 from fulgur-rs/fix/flpdf-67h8d-copy-encryption-length
- Merge pull request #2077 from fulgur-rs/fix/flpdf-043td-linearize-version-floor
- Merge pull request #2072 from fulgur-rs/fix/flpdf-eetrz-linearized-extends
- Merge pull request #2071 from fulgur-rs/fix/flpdf-7ss5w-slice-lifetime
- Merge pull request #2066 from fulgur-rs/fix/flpdf-psgss-preserve-part9-order
- *(writer)* cover sparse visited storage
- normalize source-shape snapshots on Windows
- *(flate)* terminate qpdf correspondence classification
- *(parser)* drop stale conflict import
- Revert perf(tokenizer): consume object-stream header integers from live buffers
- *(tokenizer)* consume object-stream header integers from live buffers
- move live parser token values
- combine live token compact extraction
- compact live scalar tokens and skip redundant drops
- upgrade cached resolver without cloning weak state
- cover flate codec invariant
- reuse flate output storage across small writes
- converge qpdf writer and parser hot paths
- clarify flpdf module responsibilities
- Merge pull request #2038 from fulgur-rs/fix/flpdf-u40ck-job-json-order
- *(encryption)* describe the deviation by the key that reaches the provider
- *(encryption)* record the short-raw-key deviation in the module doc
- *(linearization)* pin the part-9 head anchor against qpdf
- Merge pull request #2028 from fulgur-rs/fix/flpdf-5h1ru-part9-pages-head-rank
- preserve ObjStm Flate route guard
- *(linearization)* share ObjStm payload ownership
- Merge pull request #2017 from fulgur-rs/perf/flpdf-ymuj-6-40-type-predicate
- Merge pull request #2013 from fulgur-rs/fix/flpdf-0nlqs-attachment-page-ops

## [0.6.0](https://github.com/fulgur-rs/flpdf/compare/v0.5.1...v0.6.0) - 2026-09-15

### Added

- add qpdf runtime stream-filter registry
- use live queue for specialized standard writer
- *(job)* expose canonical collate configuration
- *(job)* expose canonical empty input configuration
- *(writer)* route Preserve with source ObjStm through the live queue
- route ordinary rewrites through qpdf job
- *(job)* add Config builder methods for attachment mutation
- *(job)* add qpdf's argv grammar foundation to initialize_from_argv
- *(cli)* route page-label transforms through QPDFJob
- *(job)* port qpdf page-label argv config
- *(job)* align qpdf create and write lifecycle
- *(reader)* add qpdf warning drain boundary
- *(pdf)* port QPDF::getExtensionLevel/getVersionAsPDFVersion (flpdf-wd2e)
- *(json)* expose ObjectHandle write_json/get_json and implement test_98 (flpdf-wkju)
- *(reader)* construct canonical document before classic trailer parse
- *(writer)* share qpdf trailer emission contract
- add structured qpdf exception primitive
- port qpdf UTF-8 utility
- port qpdf integer base formatting
- port qpdf safe_fopen utility
- port qpdf memory-file recovery lifecycle

### Fixed

- *(pages)* invalidate prepared cache before splice
- place later page objects before their map entries
- repair page trees before multi-source page planning
- make shallow copy resolve its receiver
- propagate JSON attachment donor policies
- *(test)* use raw user set length assertion
- *(linearization)* keep raw projection route lint clean
- *(linearization)* place classic thumbnails before outlines
- *(xref)* preserve qpdf recovery diagnostics on live source
- *(xref)* preserve diagnostics during live recovery
- *(xref)* preserve live recovery boundaries
- *(xref)* scan recovery entries from the live source
- preserve raw foreign-copy retry state
- route raw object identity consumers through QpdfObjGen
- *(linearization)* honor qpdf user gates for part7 owners
- *(writer)* branch child references on the raw identity
- *(identity)* settle object zero as null instead of leaving it unresolved
- *(identity)* normalize object number zero handles
- *(encryption)* accept plaintext copy donors as no-op
- *(qtest)* preserve ObjStm DecodeParms warning context
- *(attachments)* accept direct catalog roots
- *(cli)* apply transformations before JSON output
- *(object-handle)* allow boxed containment collection
- reconcile ADBE on indirect PCLm roots
- preserve qpdf linearized ObjStm within-part order
- *(writer)* reserve xref stream before late refs
- *(writer)* number specialized late trailer references
- *(writer)* preserve compressible object count bound
- *(writer)* consult live generations during eligibility
- *(writer)* snapshot generate membership before preparation
- *(writer)* encrypt live page containers
- *(writer)* keep encrypted root discovery live
- *(writer)* number late qdf trailer streams
- satisfy live root serializer lint
- align specialized live writer with qpdf edge cases
- align specialized queue with qpdf write passes
- *(linearize)* preserve UseOutlines shared page hints
- preserve child context and live allocation accounting
- *(inspection)* key recovered stream EOL by source offset
- keep qpdf's dictionary error for an indirect null root
- reframe qpdf integer overflow warnings
- preserve qpdf recovery range errors
- reframe resolver runtime parse failures
- match qpdf object selector parsing
- match qdf encrypted stream framing
- keep the primary page source connected
- mirror qpdf page source teardown boundary
- report page-range allocation failures
- preserve fresh fallback for merge ordering
- preserve cross-section hint identifier order
- preserve encrypted input in job JSON writes
- match qpdf annotation stream allocation order
- preserve annotation replay allocation provenance
- order page merge writer keys by occurrence
- match page label option table diagnostics
- preserve page occurrence provenance
- match qpdf inline image resource lookups
- complete split-pages warning parity
- keep attachment routes from discarding arguments and bytes
- route attachment CLI through QPDFJob
- align preserve linearized ObjStm emission order
- start the foreign allocator at the primary maximum
- preserve qpdf inspection combinations
- keep qpdf root and pages classification at the walk entry
- resolve signature fields null checks
- preserve indirect acroform and null signature keys
- start the classic table where qpdf starts it
- end a trailer keyword at any delimiter
- reject zero startxref before xref reads
- align qpdf classic xref error diagnostics
- use explicit stacks for deep page trees
- preserve explicit job normalization
- align show-object extraction parity
- *(job)* label replace-input progress with its real destination
- *(cli)* preserve qpdf write and file error boundaries
- *(cli)* route top-level replace-input through QPDFJob
- *(page)* keep the AcroForm /DR lookup lazy
- *(job)* accept empty page selections and match qpdf's parity parsing
- *(job)* align page-spec groups and ranges with qpdf
- *(pages)* recurse inside the kids loop like qpdf
- *(pages)* reuse qpdf cycle exception in splice
- *(writer)* keep reserved and swapped objects in the live view
- *(writer)* keep compressed members and the direct root in the live route
- *(writer)* guard the container recursion and unify the xref gating
- *(writer)* route Preserve-with-no-source-ObjStm through the live queue
- keep the input version floor on the job, not the writer
- *(cli)* restore the qpdf create/write boundary for ordinary rewrites
- normalize job file errors like qpdf
- deliver canonical xref warnings through live sink
- *(job)* match qpdf's page-label error class and empty-spec guard
- *(xref)* retain ObjStm members after stream warnings
- *(resolver)* treat a post-reconstruction compressed entry as not found
- *(xref)* keep the ObjStm source in the member description template
- *(xref)* propagate ObjStm member descriptions
- *(job)* stop duplicating diagnostics at the new write boundary
- *(xref)* release the entry-table borrow before resolving a compressed object
- *(xref)* raise EOF after endobj instead of inventing a bootstrap extent
- *(annotation_object_helper)* close the A6/A7/A8 bridge in this file
- *(page_object_helper)* close the shared attribute-walk's A6/A7 bridge
- *(objecthandle)* migrate reader/resolver's own A7 bridge callers to try_* accessors
- preserve recovered reused-generation catalog
- *(xref)* skip the offset-0 retry for a canonical trailer owner
- *(job)* drain warnings after the post-write steps, as qpdf does
- *(stream)* route filterable() warnings through the parsed-offset owner
- preserve qpdf warning object context
- *(xref)* let the document own its repair warnings, and keep qpdf's terminal message
- *(parser)* mark ContentHandleResolver::indirect_handle unreachable via cov:ignore block
- *(writer)* route suppressed object-stream modes through the plain writer
- *(writer)* keep XRef exclusion, ADBE arbitration and normalization context in QDF
- *(pdf)* clamp the extension level through the canonical accessor
- *(job)* move replace-input completion into write_qpdf (E-4/E-6/E-21)
- *(reader)* keep a reconstruction that ran during the trailer parse
- *(job)* copy source ObjStm containers instead of blank placeholders
- *(job)* preserve primary ObjStm across page merges
- *(writer)* exclude every writer-trimmed trailer key from live seeds
- *(writer)* harden plain live-queue seed collection
- *(writer)* connect plain disable to live queue
- *(job)* map direct stdout reservation failures
- *(content)* honor qpdf Form pipe false contract
- *(job)* preserve auto password diagnostic order
- *(reader)* preserve qpdf promotion and shared value identity
- *(writer)* keep the writer-owned /Root out of source trailer filtering
- *(writer)* return space_before_zero at the header newline
- *(writer)* centralize classic xref table emission
- *(linearization)* normalize extra header separator
- *(check)* match qpdf parsing diagnostics
- *(reader)* keep unnamed-input described stream warnings paren-free
- *(reader)* preserve qpdf description after indirect length resolution
- *(linearization)* reuse loaded hint data during show
- *(overlay)* match qpdf QDF allocation order
- *(acroform)* preserve qpdf stream warning descriptions
- *(engine)* parse a processed memory file under the existing document identity
- *(qutil)* match qpdf's stream and strerror rendering in the ported helpers
- align test 61 with qpdf process and canonical types

### Other

- *(linearization)* reuse prepared page sequence
- Merge pull request #2009 from fulgur-rs/perf/flpdf-ymuj-6-41-inline-boundary
- bound linearization code generation footprint
- Merge pull request #2004 from fulgur-rs/perf/flpdf-ymuj-6-34-page-user-reuse
- reuse page-user map for later linearization pages
- document linearization coverage terminator
- cover linearization reachability fallbacks
- reuse optimization reachability for linearization
- Merge pull request #1997 from fulgur-rs/perf/flpdf-ymuj-6-31-object-count-bound
- Merge pull request #1994 from fulgur-rs/fix/flpdf-lrm3u-primary-document-graph
- Merge pull request #1995 from fulgur-rs/fix/flpdf-fwqm1-rustdoc-summary
- Merge pull request #1996 from fulgur-rs/fix/flpdf-3yn9-48-112-shallow-copy
- *(linearization)* cover Preserve identity guards
- *(linearization)* retain Preserve ObjStm container identity
- Merge pull request #1983 from fulgur-rs/perf/flpdf-ymuj-6-28-cached-raw-route
- *(linearization)* cache raw projection route decision
- Document stream dictionary errors
- Test stream dictionary resolver error propagation
- Add resolving stream dictionary accessor
- *(linearization)* consolidate hint generation boundary
- Remove test 31 Pdf::resolve bridge
- Merge pull request #1970 from fulgur-rs/perf/flpdf-ymuj-6-25-qpdf-object-users
- *(linearization)* query the inverse user map per closure object
- *(optimization)* cover invalid ObjectRef projection
- *(linearization)* remove persistent ObjectRef user projections
- Merge pull request #1968 from fulgur-rs/fix/flpdf-jo21-one-page-objstm
- Merge pull request #1967 from fulgur-rs/fix/flpdf-3yn9-48-101-page-label-renderer
- remove qpdf-less page-label renderer
- Merge pull request #1964 from fulgur-rs/fix/flpdf-3yn9-48-100-page-plan-surface
- Merge pull request #1963 from fulgur-rs/fix/flpdf-9zbro-linearized-objstm-extensions
- Fix linearized Generate ObjStm setup membership
- Merge pull request #1961 from fulgur-rs/fix/flpdf-pk64o-linearize-thumbnail-order
- *(linearization)* document unreachable thumbnail branches
- Merge pull request #1957 from fulgur-rs/fix/flpdf-3yn9-48-97-attachmentinfo
- Merge pull request #1956 from fulgur-rs/fix/flpdf-pwyo2-linearization-raw-followups
- Merge pull request #1955 from fulgur-rs/fix/flpdf-1j3p-remove-typed-label-bridge
- Merge pull request #1953 from fulgur-rs/perf/flpdf-ymuj-6-20-live-source
- *(xref)* update canonical live source route contract
- *(qpdf)* record live xref source ownership
- *(xref)* document defensive coverage edges
- *(xref)* cover source-window retries
- *(xref)* cover live source boundaries
- *(xref)* keep canonical sections source-windowed
- *(xref)* load canonical source windows through resolver
- *(xref)* guard canonical live source loading route
- Merge pull request #1952 from fulgur-rs/fix/flpdf-8q38-xref-ownerless
- normalize source guards across platforms
- strengthen xref oracle coverage
- prove canonical xref candidate reachability
- Merge pull request #1950 from fulgur-rs/fix/flpdf-3yn9-48-46-c11
- cover canonical TIFF predictor decode path
- remove qpdf-less recovering filter API
- remove qpdf-less passthrough codec label bridge
- cover raw preserve seed boundaries
- cover unprojectable writer-order keys
- cover raw identity projection boundaries
- *(linearization)* initialize fallback plan directly
- *(linearization)* cover manual part7 owner fallback
- *(linearization)* derive ObjStm page owners from object users
- *(linearization)* derive page reach from object users
- *(object-handle)* move tree ownership to NNTree
- *(linearization)* move writer-owned renumber map
- *(linearization)* cover selected hint setup errors
- *(linearization)* retain only selected hint payload
- Merge pull request #1933 from fulgur-rs/perf/flpdf-ymuj-6-11-token
- Merge pull request #1939 from fulgur-rs/fix/flpdf-kod35-raw-renumber
- Merge pull request #1931 from fulgur-rs/refactor/flpdf-3yn9-48-93-c28
- Merge pull request #1926 from fulgur-rs/test/flpdf-kirsw-qpdf-api-golden
- *(identity)* use one raw qpdf object generation
- Merge pull request #1932 from fulgur-rs/refactor/flpdf-3yn9-48-94-e12-page-transform
- route pages transforms through QPDFJob
- Merge pull request #1924 from fulgur-rs/fix/flpdf-3sbf-object-zero-normalization
- Merge pull request #1921 from fulgur-rs/forward/flpdf-ymuj-6-9-to-main
- *(optimization)* compact small object-user sets
- *(linearization)* derive page users from optimization maps
- Merge pull request #1912 from fulgur-rs/refactor/flpdf-ymuj-6-7-xref-map
- *(linearization)* reuse xref offsets across passes
- Merge pull request #1910 from fulgur-rs/refactor/flpdf-ymuj-6-6-linear-final-sink
- *(job)* update plaintext copy donor expectation
- Merge pull request #1904 from fulgur-rs/refactor/flpdf-ymuj-6-5-qpdfobjgen-width
- Merge pull request #1905 from fulgur-rs/fix/flpdf-nrulb-status-precedence
- *(resolver)* move source extents into cache entries
- Merge pull request #1899 from fulgur-rs/fix/flpdf-hy1g2-show-encryption
- Merge pull request #1898 from fulgur-rs/fix/flpdf-x8bje-parser-description
- *(object-handle)* remove reverse containment bookkeeping
- Merge pull request #1894 from fulgur-rs/fix/flpdf-xpch-empty-overlay
- Merge pull request #1893 from fulgur-rs/refactor/flpdf-ymuj-8-xref-table
- Merge pull request #1891 from fulgur-rs/fix/flpdf-tdf8-direct-root-attachments
- Merge pull request #1885 from fulgur-rs/refactor/flpdf-ydwg-json-transform
- Merge pull request #1883 from fulgur-rs/refactor/flpdf-ymuj-3-10-identity-tags
- *(object-handle)* remove stale mutation generation mapping
- *(object-handle)* guard against mutation counter reintroduction
- *(object-handle)* compact large descriptions
- Merge pull request #1876 from fulgur-rs/refactor/flpdf-ymuj-3-8-mutation-state
- Merge pull request #1875 from fulgur-rs/refactor/flpdf-ymuj-3-7-state-owners
- Merge pull request #1873 from fulgur-rs/refactor/flpdf-ymuj-5
- Merge pull request #1871 from fulgur-rs/refactor/flpdf-ymuj-3-6-canonical-cell
- *(object-handle)* keep empty stream filter state lazy
- *(object-handle)* cover dead containment aliases
- *(object-handle)* compact containment parent storage
- *(object-handle)* cover unmatched owner removal
- *(object-handle)* cover state owner transitions
- *(object-handle)* inline single state owner
- Merge pull request #1864 from fulgur-rs/refactor/flpdf-ymuj-3-4
- Merge pull request #1865 from fulgur-rs/refactor/flpdf-ymuj-6-live-map
- cover removed source ObjStm Preserve planner
- Merge pull request #1862 from fulgur-rs/refactor/flpdf-dz48
- correct xref diagnostic ownership assertions
- Merge pull request #1857 from fulgur-rs/refactor/flpdf-ymuj-4
- move QDF Generate to live queue
- pin QDF Generate live route
- cut over plain Generate to live queue
- *(writer)* annotate unreachable outside-route branch
- *(writer)* cover outside plain route guard
- *(writer)* classify plain routes by behavior
- apply rustfmt to late trailer reservation
- Merge pull request #1846 from fulgur-rs/test/flpdf-jvud-preserve-no-objstm
- *(writer)* resolve startxref to classify the fixture xref form
- *(writer)* pin the fixture's source xref form
- *(writer)* pin the whole plain route region as one expression
- *(writer)* pin the complete Disable-shaped binding expression
- *(writer)* pin the eligibility predicate and the standalone xref header
- *(writer)* pin the full Preserve guard and ungate local xref-form checks
- *(writer)* normalize route contract source line endings
- *(writer)* bind the Preserve route check and fix the xref fixture free entry
- *(writer)* pin empty Preserve object-stream membership
- Merge pull request #1848 from fulgur-rs/fix/flpdf-r96x-preserve-source-order
- Merge pull request #1847 from fulgur-rs/refactor/flpdf-zv0i-source-objstm-owner
- *(writer)* use canonical source ObjStm snapshot
- *(reader)* share compressible walk with tests
- *(writer)* expose generate extensions membership gap
- *(writer)* mark legacy QDF continuation
- *(writer)* finish root cutover coverage
- *(writer)* pin root callback ordering
- *(writer)* cover encrypted QDF edge paths
- *(writer)* cover encrypted QDF streams
- *(writer)* exercise legacy root child emission
- *(writer)* cover legacy compact root emission
- *(writer)* cover planned root serializer branches
- *(writer)* lock root cutover and caller zero
- *(writer)* remove legacy ADBE snapshot bridge
- *(writer)* keep qdf coverage comment aligned
- *(writer)* cover shared late trailer calls
- *(writer)* close qdf patch coverage
- *(writer)* cover qdf discovery boundaries
- *(writer)* cover qdf late discovery edges
- *(writer)* move qdf normalize into live queue
- Merge pull request #1839 from fulgur-rs/refactor/flpdf-pclm-live
- move PCLm emission to shared live writer
- account for direct root coverage boundaries
- keep dynamic helper out of production trait
- cover remaining live serializer paths
- cover specialized live emission boundaries
- cover specialized live writer boundaries
- cover dynamic encrypted emission
- Merge pull request #1834 from fulgur-rs/fix/flpdf-f7a2
- isolate shared-value allocation measurements by thread
- cover reserved ObjectHandle debug state
- assert measured ObjectHandle shapes
- measure shared ObjectHandle value allocation
- clarify shared disconnect visited identity
- co-locate ObjectHandle auxiliary state
- preserve ObjectHandle alias mutations in shared state
- route ObjectHandle reads through shared value state
- introduce shared ObjectHandle value state
- pin shared ObjectHandle allocation budget
- *(cli)* remove flpdf-only dump-object command
- avoid snapshots in object shape predicates
- record the containment reverse edge in the module doc
- record containment edge qpdf deviation
- remove direct value ownership history
- normalize route contract source line endings
- *(object)* remove final resolution facades
- Merge pull request #1824 from fulgur-rs/chore/remove-show-stream
- *(cli)* remove flpdf-only show-stream command
- Merge pull request #1822 from fulgur-rs/feature/flpdf-3yn9-48-23-30
- mark the show-stream passthrough-codec marker as a qpdf deviation
- route inspection filter access through canonical handles
- route struct tree drop passes through canonical handles
- Merge pull request #1819 from fulgur-rs/feature/flpdf-3yn9-48-23-27
- normalize rotation route source line endings
- route page rotation through canonical handles
- route overlay page through canonical handles
- route annotation accessors through canonical handles
- Merge pull request #1814 from fulgur-rs/feature/flpdf-j20m-specific-bugs
- route PCLm planning through canonical handles
- Merge pull request #1812 from fulgur-rs/feature/flpdf-gzyp
- Merge pull request #1802 from fulgur-rs/feature/flpdf-5cp6
- Merge pull request #1799 from fulgur-rs/feature/flpdf-an95-encryption-parameters
- guard document-wide lazy resolution
- satisfy linearization plan lint
- Merge pull request #1793 from fulgur-rs/feature/flpdf-skim
- record page-copy provenance without rescanning
- Merge pull request #1783 from fulgur-rs/feature/flpdf-zu6l-merge-and-split
- exclude unreachable page identity overflow
- Merge remote-tracking branch 'origin/main' into feature/flpdf-zu6l-merge-and-split
- route merge-and-split through QPDFJob
- Merge pull request #1779 from fulgur-rs/feature/flpdf-25kg-64-split-pages
- cover split resource parse warnings
- Merge pull request #1777 from fulgur-rs/feature/flpdf-25kg-62-stream-line-terminators
- Merge pull request #1776 from fulgur-rs/feature/flpdf-k4bp
- Merge pull request #1775 from fulgur-rs/feature/flpdf-3yn9-48-81
- cover preserve external stream files
- Merge pull request #1770 from fulgur-rs/feature/flpdf-copy-annotations
- Fix qpdf copy-annotations page replay parity
- refactor page ranges through qpdf parser
- refactor writer accessors through canonical handles
- migrate linearization writer accessors to canonical handles
- Merge pull request #1763 from fulgur-rs/feature/flpdf-3yn9-48-76-xref-errors
- migrate rewrite renumber accessors to canonical handles
- Merge pull request #1760 from fulgur-rs/feature/flpdf-v7vr
- migrate FormField accessors to canonical handles
- use canonical handles for appearance rendering
- use canonical handles for page extraction mutations
- migrate thread bead accessors to canonical handles
- migrate outline remap to canonical handles
- migrate AcroForm field prune to canonical handles
- migrate optimization accessors to canonical handles
- align linearization accessor consumers
- Merge pull request #1749 from fulgur-rs/feature/flpdf-25kg-60-invalid-objects
- cover null-valued resource entries and correct the parent-cursor note
- migrate remaining job page resource JSON accessors
- Merge pull request #1748 from fulgur-rs/feature/flpdf-hrgj
- Merge pull request #1738 from fulgur-rs/feature/flpdf-25kg-58-check-show-xref
- Merge pull request #1747 from fulgur-rs/feature/flpdf-3yn9-48-23-7
- cover null-valued widget field entries
- document llvm coverage branch joins
- cover signature helper branches
- cover acroform file bridge cutover
- cut over acroform file bridges
- Merge pull request #1745 from fulgur-rs/feature/flpdf-25qd
- Merge pull request #1744 from fulgur-rs/feature/flpdf-k4tn
- Merge pull request #1734 from fulgur-rs/feature/flpdf-25kg-54-error-condition-xref
- cover the paths the new table offset reaches
- describe the open errors this route actually returns
- use byte strings in the delimiter test
- cover the delimiter sets and the header rejection
- avoid uncovered strict-open test branch
- cover qpdf xref diagnostic boundaries
- update qpdf-shaped recovery expectations
- Merge pull request #1732 from fulgur-rs/feature/flpdf-shlk
- Merge pull request #1730 from fulgur-rs/feature/flpdf-y88w
- drop the CLI's dead PDF parameter too
- remove dead PDF parameters from handle helpers
- compare deep-tree check and json output with qpdf
- attach live ResourceReplacer to appearance streams
- *(route-matrix)* retire the dirty bridge from the live tables
- *(object)* [**breaking**] remove dirty tracking bridge
- cover stream inspection branches
- *(overlay)* exclude the gate's mismatch report from patch coverage
- *(overlay)* drop the stale cov:ignore on the DR-merge gate
- *(overlay)* restore the copy-annotations byte gate
- *(outline)* route helpers through canonical handles
- *(page)* route final page-tree clear through handles
- Merge pull request #1717 from fulgur-rs/feature/flpdf-3yn9-48-7-3
- *(page)* route annotation flattening through canonical handles
- Merge pull request #1716 from fulgur-rs/feature/flpdf-3yn9-48-23-2
- Merge pull request #1715 from fulgur-rs/feature/flpdf-25kg-51
- Merge pull request #1710 from fulgur-rs/feature/flpdf-lxmn
- Merge pull request #1712 from fulgur-rs/feature/flpdf-e72g
- Merge pull request #1709 from fulgur-rs/feature/flpdf-rn4k
- *(qtest)* walk all objects in the tokenizer runner
- *(reader)* [**breaking**] remove facade object cache after canonical cutover
- Merge pull request #1707 from fulgur-rs/feature/flpdf-gd1q
- Merge pull request #1706 from fulgur-rs/feature/flpdf-7l5e
- Merge pull request #1705 from fulgur-rs/feature/flpdf-nyzp
- Merge pull request #1701 from fulgur-rs/feature/flpdf-bkhw
- *(writer)* mark the direct-root closure terminator cov:ignore
- *(writer)* drop the needless mut on the xref row builder
- *(writer)* cover the self-referential object stream guard
- *(writer)* mark multi-line live-body call terminators cov:ignore
- *(writer)* cover ObjStm registration pruning and live /Extends discovery
- Merge pull request #1698 from fulgur-rs/feature/flpdf-3yn9-48-65
- *(writer)* cite the early return and reconcile the matrix rows
- *(writer)* pin Preserve-no-source == Disable, record D2/D65 findings
- Merge pull request #1692 from fulgur-rs/feature/flpdf-3yn9-48-7
- cover qpdf job rewrite setters
- normalize route guard source newlines
- record ownerless xref route cutover
- *(xref)* [**breaking**] remove ownerless xref public route
- include xref wrapper close in coverage ignore
- ignore defensive xref wrapper edge
- format xref warning edge comments
- mark defensive xref warning edges
- cover canonical xref warning sink edges
- pin the single-site precondition of the teardown order check
- document unreachable xref recovery branch
- cover canonical nonzero recovery path
- cover canonical xref handoff boundaries
- keep canonical xref ownership single
- *(job)* name the error variant argfile reads actually return
- *(job)* cover the argument-file final-line case, mark stdin as cov:ignore
- *(page)* cover non-name page type error
- *(page)* migrate helper to resolving accessors
- Merge pull request #1682 from fulgur-rs/feature/flpdf-waly
- Merge pull request #1680 from fulgur-rs/feature/flpdf-lomd
- Merge pull request #1678 from fulgur-rs/feature/flpdf-kt4z
- *(reader)* [**breaking**] remove dead qtest source-reread and fallback-budget machinery
- Merge pull request #1676 from fulgur-rs/feature/flpdf-buy0
- *(job)* exclude the unreachable catalog guards from coverage
- *(job)* cover the catalog guards on the page-label route
- *(job)* cover page-label argv termination errors
- Merge pull request #1673 from fulgur-rs/feature/flpdf-thb2
- Merge pull request #1671 from fulgur-rs/feature/flpdf-5snx
- Merge pull request #1670 from fulgur-rs/feature/flpdf-92r5
- *(xref)* evaluate the assertion payload eagerly for coverage
- *(xref)* check the ObjStm member context on warnings, not on errors
- *(route-matrix)* keep the B22 compressed-retry probe open
- *(xref)* cover ObjStm description enum
- Merge pull request #1665 from fulgur-rs/feature/flpdf-3yn9-48-5
- *(job)* cover both write-boundary reporting arms
- *(job)* cover multi-source preparation edge
- *(job)* cover lifecycle dispatch edges
- *(xref)* drop needless mut in the new bootstrap extent tests
- *(xref)* align bootstrap ObjStm resolution
- Merge pull request #1657 from fulgur-rs/feature/flpdf-3yn9-48-31
- use resolving handles in plain writer
- Merge pull request #1653 from fulgur-rs/feature/flpdf-3yn9-48-29
- *(job)* assert warning drain on attachment inspection
- *(xref)* route canonical-owner xref stream decode through get_stream_data
- Mark xref route plan verification steps complete
- Cover trailer parser error routes
- Cover canonical classic trailer diagnostics
- Align xref trailer and previous-section routes with qpdf
- *(xref)* adapt the synthetic warnings to the four-argument builder
- keep linearization error docs lint-clean
- cover structured linearization errors
- *(xref)* extend the coverage marker past the closing brace
- *(xref)* mark the now-empty diagnostic forwarding loop
- Align xref test owner with parse guard
- Cover canonical xref error boundaries
- Cover canonical xref failure branches
- Cover canonical xref edge paths
- Route xref reads through the canonical resolver
- Expose canonical xref object reads
- *(parser)* unify content-stream parsing into QPDFParser's content_stream mode
- Merge pull request #1642 from fulgur-rs/feature/flpdf-3yn9-48-28
- Merge pull request #1641 from fulgur-rs/feature/flpdf-6f6h
- Revert the suppressed-mode routing change
- *(writer)* mark the arbitrated-root call terminators
- Preserve direct-root ADBE extensions
- Merge pull request #1636 from fulgur-rs/feature/flpdf-fhzm
- *(writer)* extend the coverage marker past the closing brace
- *(writer)* wrap the provenance block for coverage attribution
- *(writer)* simplify the arbitrated root emission
- Preserve object streams in QDF plain writes
- Merge pull request #1638 from fulgur-rs/feature/flpdf-88sf
- Merge pull request #1632 from fulgur-rs/feature/flpdf-3yn9-48-3
- *(pdf)* document the clamp warning on get_extension_level
- *(pdf)* drop the unreachable assertion formatter
- *(job)* cover write_qpdf completing replace-input without run()
- Merge pull request #1628 from fulgur-rs/feature/flpdf-3yn9-48-12
- Merge pull request #1620 from fulgur-rs/feature/flpdf-clq9
- Merge pull request #1624 from fulgur-rs/feature/flpdf-j2bt
- Merge pull request #1618 from fulgur-rs/refactor/flpdf-3yn9-48-42
- *(attachments)* unwrap the payload Rc instead of copying it
- *(embedded-files)* qualify the error contract and record the warning delta
- *(embedded-files)* finish the payload migration audit
- *(embedded-files)* correct payload errors, C27 anchors and the migration delta
- *(embedded-files)* migrate EmbeddedFileStream::payload to the canonical stream pipeline
- Merge pull request #1609 from fulgur-rs/feature/flpdf-3yn9-48-53
- *(writer)* mark the unreachable direct-stream seed descent cov:ignore
- *(writer)* cover the direct-stream seed arm; ignore defensive depth bound
- *(writer)* thread depth argument through seed collector unit tests
- *(writer)* cover stale ADBE orphan child
- Merge pull request #1606 from fulgur-rs/feature/flpdf-3yn9-48-58
- *(content)* clarify legacy pipe overload
- Merge pull request #1602 from fulgur-rs/feature/flpdf-3yn9-48-64
- Merge pull request #1601 from fulgur-rs/feature/flpdf-hv7d-1
- Merge pull request #1600 from fulgur-rs/feature/flpdf-2yq5
- *(flatten)* follow renumbered appearance via page /Resources/XObject
- *(flatten)* verify written appearance form subtype
- Merge pull request #1598 from fulgur-rs/feature/flpdf-innn
- Merge pull request #1596 from fulgur-rs/feature/flpdf-lkat
- Merge pull request #1595 from fulgur-rs/feature/flpdf-940i
- Merge pull request #1593 from fulgur-rs/feature/flpdf-o8fm
- Merge pull request #1594 from fulgur-rs/refactor/flpdf-3yn9-48-46
- Merge pull request #1592 from fulgur-rs/feature/flpdf-3yn9-48-20
- *(object-handle)* cover JSON resolution after re-promotion
- *(object-handle)* remove redundant assignment ownership walk
- *(reader)* expose makeIndirectObject alias and promotion differences
- *(reader)* verify provider remains usable after candidate traversal
- *(reader)* own qpdf compressible object traversal
- *(reader)* reproduce stale-generation handle removal gap
- Merge pull request #1586 from fulgur-rs/feature/flpdf-3yn9-48-62
- Merge pull request #1587 from fulgur-rs/refactor/flpdf-3yn9-48-2
- Merge pull request #1583 from fulgur-rs/feature/flpdf-3yn9-48-55
- Merge pull request #1585 from fulgur-rs/feature/flpdf-3yn9-48-50
- Merge pull request #1584 from fulgur-rs/feature/flpdf-3yn9-48-56
- *(writer)* mark direct-root coverage fixture
- *(writer)* annotate unreachable coverage callbacks
- *(writer)* cover trailer filtering branches
- *(writer)* cover shared trailer route boundaries
- *(writer)* route plain trailer through shared owner
- *(writer)* require live trailer owner in plain xref
- *(writer)* pin shared qpdf trailer forms
- Merge pull request #1581 from fulgur-rs/refactor/flpdf-3yn9-48-36
- name qpdf what case tuple
- Merge pull request #1578 from fulgur-rs/refactor/flpdf-3yn9-48-40
- remove legacy JSON stream payload routes
- Merge pull request #1577 from fulgur-rs/refactor/flpdf-3yn9-48-39
- Merge pull request #1576 from fulgur-rs/feature/flpdf-3yn9-48-57
- *(writer)* document xref overload shape
- remove inert removed-object snapshot state
- Merge pull request #1571 from fulgur-rs/feature/flpdf-25kg-45-parsing
- *(check)* cover parsing error paths
- Merge pull request #1567 from fulgur-rs/feature/flpdf-25kg-44-attachments
- Merge pull request #1561 from fulgur-rs/feature/flpdf-atdi
- cover qtest exception parity primitives

## [0.5.1](https://github.com/fulgur-rs/flpdf/compare/v0.5.0...v0.5.1) - 2026-09-06

### Added

- *(object)* expose qpdf primitives to qtest tools
- port qpdf integer width accessors
- add qpdf image optimization
- *(cli)* add keep-files-open page-job parity
- *(cli)* close appearance-stream generation parity gap
- port qpdf comma-separated collate groups
- add qtest renumber helper
- port qpdf R2 encryption permissions

### Fixed

- *(cli)* preserve qpdf check warning order
- preserve resolver EOF seek failures
- track initial bootstrap read separately
- distinguish bootstrap seek from read failures
- *(cli)* align remaining qpdf file errors
- *(cli)* preserve non-open page errors
- *(pages)* preserve empty-primary AcroForm state
- *(acroform)* record appearance resource mutations before the fallible rewrite
- *(acroform)* propagate appearance warning failures
- *(inspection)* keep recovered stream framing
- *(reader)* pipe full recovered encrypted stream length
- *(job)* keep qpdf's linearization warning order under deferred replay
- *(linearization)* match qpdf bound-check diagnostics
- *(reader)* keep the read description on expected-endobj warnings
- *(reader)* keep resolver stack lint-clean
- *(reader)* preserve qpdf offset-read warning context
- *(linearization)* apply the merge order key to page closures too
- preserve qpdf order for multi-source linearization
- *(cli)* linearize page operations
- *(writer)* emit generated ObjStm containers with qpdf's fixed dictionary order on the plain route
- *(writer)* use qpdf ObjStm ordering for decrypted sources
- *(writer)* report qpdf's pushMD5Pipeline error for static plus deterministic IDs with encryption
- *(writer)* give static ID precedence over deterministic ID
- *(job)* batch configured attachment donors and skip empty copy batches
- *(cli)* copy attachments from repeated donor groups
- *(encryption)* keep deviation marker syntax valid
- *(encryption)* support AES-192 raw keys
- *(encryption)* apply qpdf's AES provider fallback to every non-16/24/32 raw key length
- *(encryption)* accept overlength raw hex keys
- align password-mode edge cases and verbose propagation with qpdf
- *(reader)* report qpdf password recovery retries
- *(cli)* honor password modes for encryption
- *(encryption)* match qpdf hex decoding
- mirror qpdf PCLm late trailer references
- preserve attachment path bytes in errors
- preserve qdf object stream extends
- retain unplanned object stream extends targets
- retain unplanned object stream extends targets
- keep qdf object stream helper structural
- preserve encrypted qdf object stream layout
- restore object stream recovery and encrypted preserve
- route object nulling through replace_object
- preserve non-UTF-8 bytes across CLI job surfaces
- scope object stream planning to reachable objects
- remove multi-source pre-write reachability sweep
- scope linearization prepass to reachable objects
- apply no-warn before every job input open
- defer reachability to writer output
- preserve non-UTF-8 CLI arguments
- preserve raw qpdf input descriptions
- *(dct)* reject reserved markers in default decoder
- document DCT reserved-marker silent-acceptance divergence
- preserve cursor child identity
- complete deviation-marker consistency (5th Codex review round)
- use #[deprecated] for pdf_unique_ids and correct stale ref_chain claim
- use #[deprecated] for the separable read_window/read_to_owned seam
- extend deviation marker through the retry call and scope the audit table
- correct qpdf-deviation marker placement and classification
- use the captured foreign-source description in check diagnostics
- *(qtest)* preserve foreign stream warning source
- fix qpdf object stream warning context
- free cached stream bodies immediately after emission
- cache QDF provider output across planning
- preserve raw min-version across multi-source CLI jobs
- keep incumbent raw version string on an extension-level tie
- preserve qpdf version winner and reject invalid JSON bytes
- validate undotted version specs for qpdf integer overflow
- preserve qpdf raw version specifications
- retry invalid compression levels per stream
- preserve job JSON path bytes
- keep direct values contextless
- preserve raw job JSON bytes
- fix job JSON nested dispatch
- preserve qpdf content parser diagnostic context
- resolve unresolved operands before shallow-copy/short-circuit in merge_resources
- resolve resource categories during merges
- preserve qpdf broken button warnings
- *(qtest,json)* translate JSON-input file-open errors and preserve diagnostics
- *(reader)* preserve qpdf header diagnostic context
- *(reader)* prepare repaired xref before allocation
- *(acroform)* share direct orphan objgen bucket
- *(acroform)* retain direct orphan field bucket
- *(qtest)* preserve AcroForm warning boundaries
- exclude image masks from page image enumeration
- preserve post-open logger failures
- *(reader)* commit warning-dependent state after delivery
- exclude null-valued entries from get_resource_names
- *(job)* wire remaining job JSON options
- *(job)* preserve qpdf signed split page counts
- close page sources before opening the next
- port qpdf showPages job inspection
- align job JSON inspection diagnostics with qpdf
- wire job JSON showNpages inspection
- log JSON schema mismatches without failing jobs
- match qpdfjob C wrapper errors
- *(cli)* thread overlay/update-from-json into --empty --pages, dedup job-JSON page sources, and unify rewrite --empty --pages
- *(writer)* scope Flate compression-level mutation to write() only
- *(cli)* wire qpdf compression levels
- *(writer)* match qpdf final file-write handling
- let a --collate=0 empty page selection reach --rotate/--split-pages as a no-op
- remap outlines/dests before pruning in the InPlace page-spec route
- retain single-source page job identities
- preserve qpdf container ordering in linearization
- preserve full TIFF memory limit width
- bound TIFF predictor row memory
- align wide TIFF predictor preflight bound with the narrow check
- reject overflowing TIFF predictor geometry
- correct writeObjectStream oracle citation
- converge encrypted generated object streams

### Other

- exclude unreachable seek probe branch
- cover bootstrap seek failure path
- satisfy clippy for read error coverage
- Merge pull request #1547 from fulgur-rs/feature/flpdf-hj7v
- *(inspection)* mark the dump-object recovered-EOL trim as a qpdf deviation
- Align Form XObject conversion order
- Match qpdf zero-width linearization vector loads
- Merge pull request #1542 from fulgur-rs/feature/flpdf-ktap
- *(linearization)* cover hint resolver failures
- *(linearization)* cover qpdf bound error paths
- Merge pull request #1538 from fulgur-rs/feature/flpdf-25kg-26-resolver-hint-context
- *(reader)* cover resolver warning boundaries
- Merge pull request #1535 from fulgur-rs/feature/flpdf-d499
- drop the remaining references to the removed signature warning
- Merge pull request #1526 from fulgur-rs/feature/flpdf-ij4x
- *(linearization)* use expect_err for the deterministic-ID encryption assertion
- *(linearization)* drop the unreachable Ok arm from the deterministic-ID encryption test
- *(linearization)* cover both deterministic-ID encryption logic errors through write_linearized
- *(writer)* set deterministic ID mode explicitly
- *(writer)* cover static ID precedence
- build the two-donor job JSON with serde_json for Windows paths
- *(cli)* cover repeated attachment donor groups
- *(encryption)* cover AES-192 ECB dispatch
- *(reader)* update short AES key diagnostic
- *(encryption)* exercise authenticated key length branch
- *(encryption)* cover raw key edge branches
- *(encryption)* cover raw key length reporting
- record raw hex key provider fallback
- *(encryption)* cover overlength raw hex keys
- Merge pull request #1518 from fulgur-rs/feature/flpdf-trxw
- Merge pull request #1517 from fulgur-rs/feature/flpdf-25kg-19-verbose-recovery
- mark unexercised sink methods in the inspection verbose test
- cover default password recovery prefix
- Merge pull request #1508 from fulgur-rs/feature/flpdf-3yn9-42
- remove dead qpdf route wrappers
- restore decode_pdf_text_string PDFDocEncoding unit coverage
- cover attachment listing sink lifecycle
- remove dead qpdf route wrappers
- Merge pull request #1504 from fulgur-rs/feature/flpdf-de0t-pclm-trailer-refs
- Merge pull request #1500 from fulgur-rs/feature/flpdf-9hc-17-9-objstm-recovery
- cover reachable object stream planning branches
- fix module doc reference to the deleted writer::reachability module
- skip the live-qpdf comparison in the unreachable-stream test when unavailable
- Merge pull request #1487 from fulgur-rs/feature/flpdf-ly9j
- Merge pull request #1485 from fulgur-rs/feature/flpdf-jrio-4
- Merge pull request #1486 from fulgur-rs/feature/flpdf-hi08-encrypted-preserve-objstm
- record DCT component backend limitation
- cover default DCT marker limitation
- gate DCT marker limitation documentation
- record default DCT marker limitation
- assert page completion order
- format page completion test
- share in-place page completion
- lock in-place page completion boundary
- Merge pull request #1476 from fulgur-rs/fix/flpdf-pars-hint-groups
- Merge pull request #1474 from fulgur-rs/feature/flpdf-e584-outline-owner
- mark remaining qpdf deviations
- Merge pull request #1471 from fulgur-rs/flpdf-psi8-comment-cleanup
- remove tracker jargon from comments
- Merge pull request #1467 from fulgur-rs/feature/flpdf-9hc-15-2-ocproperties-writer
- clarify qpdf version tie semantics
- cover forced version selection branch
- cover effective version fallback branches
- cover qpdf version comparison branches
- correct lifecycle coverage rationale
- Merge pull request #1457 from fulgur-rs/flpdf-ts5k
- Merge pull request #1458 from fulgur-rs/feature/flpdf-jrio-1-cov-audit
- cover linearization writer audit gaps
- reset compression level after retry
- limit raw filename cases to Linux
- reuse reconstruction offset index
- Merge pull request #1449 from fulgur-rs/flpdf-ag95-bootstrap-stack
- Merge pull request #1450 from fulgur-rs/flpdf-vtb1
- Merge pull request #1446 from fulgur-rs/feature/flpdf-nh23-filter-docs
- record filter adapter cutover
- Merge pull request #1442 from fulgur-rs/flpdf-25kg-2-2-7-parse-overloads
- Merge pull request #1438 from fulgur-rs/flpdf-jcgq-crlf
- *(qtest)* keep test80 clone path total
- *(qtest)* port standalone annotation transform consumer
- Merge pull request #1433 from fulgur-rs/flpdf-jrio-cov-ignore-audit-batch2
- *(filespec)* exercise create_ef_stream_from_provider
- *(linearization)* decode a real Outlines Hint Table fixture
- *(job)* cover trim_field_kids depth/cycle guards and non-dict field refs
- remove stale cov:ignore markers in writer/plain (already covered)
- *(qtest)* port ownerless type error consumer
- *(qtest)* port compound type predicates
- Merge pull request #1428 from fulgur-rs/flpdf-25kg-2-5-18-qpdfjob-api
- *(qtest)* port QPDFJob API consumer
- cover swap alias no-op boundaries
- *(qtest)* port swap and replace consumer
- *(reader)* keep recovery warning location canonical
- *(acroform)* cover warning sink errors
- *(acroform)* cover canonical handle fallbacks
- fix AcroForm public link
- *(qtest)* port AcroForm field consumers
- Route top-level linearization show through QPDFJob
- *(job)* escape Windows paths in JSON fixtures
- Wire job JSON linearization checking
- Merge pull request #1403 from fulgur-rs/flpdf-egzr-8-10-6-image-json
- Merge pull request #1402 from fulgur-rs/fix/flpdf-ao97-doc-jargon
- scope make_indirect_object_handle's mutation-independence claim
- fix argv option list and foreign-handle contract accuracy
- remove internal jargon from public documentation
- Implement flattenAnnotations in job JSON
- index image optimization correspondence
- satisfy image option clippy gate
- account for stable image provider recovery edge
- close image optimization coverage gaps
- cover image optimization decisions
- cover page job validation branches
- cover single-source page planner branches
- cover canonical page merge guards
- unify single-source page job route
- require canonical qpdf page job route
- classify preserved container error path
- exclude impossible mixed-container branch
- classify preserved container invariants
- allow linearization placement arguments
- cover TIFF predictor construction failures
- cover TIFF predictor memory routes
- Merge pull request #1376 from fulgur-rs/feature/flpdf-25kg-4.12-encryption
- account for fixed AES pipeline error paths
- cut over AES consumers to PlAesPdf
- Merge pull request #1372 from fulgur-rs/flpdf-97x9-objecthandle-drop
- Merge pull request #1373 from fulgur-rs/flpdf-25kg-3-48-6-1-bootstrap-lazy
- Merge pull request #1374 from fulgur-rs/feature/flpdf-61e-r2-permissions
- make R2PermissionsConfig field boundary explicit

## [0.5.0](https://github.com/fulgur-rs/flpdf/compare/v0.4.0...v0.5.0) - 2026-08-30

### Added

- remove legacy object model routes
- port qpdf filter-on-write stream state
- *(qtest)* port large-file streaming helper
- port qpdf job JSON lifecycle
- migrate remaining objecthandle consumers
- *(object)* port qpdf type-check accessors
- complete qtest decode-level parity
- *(qtest)* make three parity suites pass
- *(qpdf)* implement top-level show-encryption inspection
- add qpdf-compatible show-xref inspection
- honor deterministic job JSON ids
- add portable qpdf job lifecycle
- add qpdf single-byte text encoders
- *(cli)* expose preserve-unreferenced writer option
- *(job)* port qpdf document check consumer
- *(job)* route attachment copy through QPDFJob
- route page splice through ObjectHandle
- *(job)* route attachment addition through QPDFJob
- *(job)* route split pages through QPDFJob
- *(job)* route multi-source page specs through QPDFJob
- *(job)* route attachment inspection through QPDFJob
- *(json)* project acroform by page widgets
- *(job)* migrate ordinary page inspection lifecycle
- *(job)* migrate JSON inspection lifecycle
- *(job)* migrate JSON route onto QPDFJob lifecycle
- *(job)* add shared qpdf lifecycle state
- route page annotations through live helpers
- wire qpdf JSON input job boundary
- add qpdf JSON document boundary
- implement qpdf JSONReactor state machine
- add deferred JSON stream providers
- add qpdf JSON value factory
- *(acroform)* gate appearance generation on need marker
- *(acroform)* merge foreign form resources
- *(acroform)* preserve foreign inherited defaults
- *(acroform)* add canonical annotation transform graph
- *(acroform)* cache canonical field associations
- canonicalize historical xref stream cache ([#851](https://github.com/fulgur-rs/flpdf/pull/851))
- *(qtest)* decode DCT streams in test driver ([#836](https://github.com/fulgur-rs/flpdf/pull/836))
- *(resources)* prune Form-owned resources ([#834](https://github.com/fulgur-rs/flpdf/pull/834))
- *(writer)* cut over full rewrite consumers to ObjectHandle
- emit writer bodies from ObjectHandle
- route object stream planning through ObjectHandle ([#820](https://github.com/fulgur-rs/flpdf/pull/820))
- add qpdf-shaped ObjectHandle encryption surface ([#818](https://github.com/fulgur-rs/flpdf/pull/818))
- *(json)* port qpdf stream JSON writer
- *(json)* route qpdf objects through ObjectHandle
- move ordinary JSON serialization to ObjectHandle
- *(object-handle)* port qpdf reserved sentinel
- *(object-handle)* port qpdf stream copying
- *(embedded-files)* migrate helper to live handles
- *(nntree)* add handle-native name tree facade
- *(filespec)* stream path attachments through providers
- *(filespec)* centralize embedded-file stream finalization
- *(object-handle)* dispatch provider-backed stream data
- *(object-handle)* add qpdf stream data provider source
- *(reader)* add qpdf new stream factory
- *(object-handle)* expose owner-aware dirty marking
- *(object)* emit qpdf dictionary accessor warnings
- *(object-handle)* expose array mutation to consumers
- *(reader)* expose qpdf xref and object enumeration
- migrate page-tree repair to canonical handles
- migrate NNTree to canonical ObjectHandle graph
- add canonical array mutation primitives
- use qpdf canonical dictionary keys
- migrate plain writer to canonical object handles
- add qpdf canonical object allocation primitive
- *(stream)* connect qpdf filter pipeline to object handles
- route QPDFWriter linearization through canonical emitter
- wire qpdf writer headers progress and PCLm
- preserve qpdf source encryption in writer
- return qpdf writer results
- match qpdf stream decode-level semantics
- preserve unreferenced qpdf writer objects
- introduce qpdf writer lifecycle
- port qpdf TIFF predictor
- *(reader)* implement resolution xref reconstruction retry and fallback
- *(xref)* read hybrid xref streams
- *(object)* port getIntValue and getIntValueAsInt
- *(object)* warn from getKey and getKeys like qpdf
- *(object)* port warnIfPossible and objectWarning
- *(object)* port QPDFObjectHandle::typeWarning through a document warn receiver
- *(linearization)* expose writer-owned pass1 output
- route document warnings through qpdf logger
- add qpdf-style shared logger
- *(stream-filter)* register SF_Crypt through the filter factory
- *(stream-filter)* add getDecodePipeline-equivalent stage factory
- *(pipeline)* add PipelineRef for borrowed-or-owned next slots
- *(pipeline)* add public Discard terminal
- *(object_handle)* unify direct and indirect object identity
- *(reader)* add Pdf::empty() canonical minimal-document factory
- *(reader)* port qpdf stream decryption pipeline
- *(reader)* decrypt strings during object parsing
- *(parser)* add qpdf string decrypter hook
- *(parser)* port live qpdf file-object parsing
- *(writer)* add emitted-object data key state
- *(linearization)* encrypt body-object strings/streams and the hint stream
- *(linearization)* write /Encrypt in the first-half trailer only
- *(linearization)* emit the /Encrypt dictionary object
- *(linearization)* build EncryptionContext and reserve its object slot
- *(linearization)* reject object-streams + encrypt + linearize
- *(linearization)* add RenumberMap::reserve_encrypt_dict_slot
- *(object_handle)* add ObjectHandle::unparse_trailer
- *(object_handle)* add ObjectHandle::unparse_stream_body
- *(object_handle)* add ObjectHandle::unparse_object_qdf
- *(object_handle)* add unparse_object with null-suppression
- *(reader)* port qpdf's EncryptionParameters and interpretCF verbatim
- *(resolver)* report a failing input source instead of swallowing it
- *(resolver)* warn on a negative stream offset instead of failing silently
- *(resolver)* port pipeStreamData's failure arm and finish-once rule
- *(resolver)* warn on a truncated stream read as qpdf does
- *(resolver)* port QPDF::pipeStreamData's read path
- *(pipeline)* port Pl_AES_PDF's remaining vector and padding controls
- *(pipeline)* port Pl_AES_PDF's encrypting CBC path and setIV
- *(pipeline)* port Pl_AES_PDF's decrypting CBC path
- *(object_handle)* share stream payloads like qpdf's shared_ptr<Buffer>
- *(resolver)* resolve uncompressed objects by streaming the input source
- *(resolver)* move qpdf's `m->warnings` onto the resolver and emit the loop warning
- *(resolver)* port qpdf's `ResolveRecorder` as a `Drop` guard
- *(reader)* own the canonical resolver and attach it to every vended handle
- *(object_handle)* carry both PDF identity and resolver on one slot
- decode stream data from an ObjectHandle dictionary
- read filter specs from an ObjectHandle stream dictionary
- add lazily-dereferencing ObjectHandle value accessors
- align annotation flatten with qpdf helper ([#619](https://github.com/fulgur-rs/flpdf/pull/619))
- *(flpdf)* complete qpdf Filespec helper D1 ([#617](https://github.com/fulgur-rs/flpdf/pull/617))
- *(flpdf)* align qpdf page document helper boundary ([#616](https://github.com/fulgur-rs/flpdf/pull/616))
- add qpdf-native ObjectHandle dereference primitive ([#620](https://github.com/fulgur-rs/flpdf/pull/620))
- *(flpdf)* migrate json_inspect.rs section builders to ObjectHandle (flpdf-9ctq) ([#613](https://github.com/fulgur-rs/flpdf/pull/613))
- *(flpdf)* migrate pdf_object_to_json to ObjectHandle (flpdf-egzr.3.2.4) ([#612](https://github.com/fulgur-rs/flpdf/pull/612))
- *(flpdf)* chase ObjectValue::Reference redirects to their terminal value ([#607](https://github.com/fulgur-rs/flpdf/pull/607))
- *(flpdf)* ObjectHandle in-place mutation API (flpdf-egzr.3.2.12) ([#606](https://github.com/fulgur-rs/flpdf/pull/606))
- *(object_handle)* add qpdf-compatible unparse/unparse_resolved
- *(object_handle)* add qpdf-compatible type_code/type_name
- *(object_handle)* promote is_resolved to public API
- *(object_handle)* round out boolean/real/name/string/reference accessors
- *(object_handle)* add Operator/InlineImage value representation
- *(reader)* get_all_object_handles and trailer_handle
- *(reader)* materialization bridge - resolve/resolve_borrowed cut onto ObjectHandle graph
- *(parser)* build the ObjectHandle graph with parsed offsets for file objects
- *(reader)* dual-write ObjectHandle resolution alongside the legacy engine
- *(reader)* canonical indirect ObjectHandle registry on Pdf
- *(object_handle)* real ObjectValue payload for direct handles
- *(object_handle)* parsed-offset sentinel and set-once contract
- *(object_handle)* scaffold ObjectHandle identity
- *(qtest)* expose canonical qpdf string operations
- *(filters)* configure filter chain limit
- *(pipeline)* add qpdf PlStdioFile terminal
- *(pipeline)* add sticky PlOStream terminal
- *(pipeline)* add qpdf-compatible PlBase64
- *(pipeline)* add PlConcatenate finish suppression
- *(pipeline)* publish contract and add PlString
- *(pipeline)* add qpdf Pl_LZWDecoder and Pl_PNGFilter components
- route ASCII and RunLength decode through pipelines
- add qpdf RunLength pipeline
- add qpdf ASCIIHex pipeline
- add qpdf ASCII85 pipeline
- *(content)* add qpdf resource replacer
- *(content)* add qpdf resource finder
- add qpdf token filter pipeline
- expose stream filter driver contract
- run stream flate through pipeline
- add qpdf stream filter driver
- *(rc4)* add qpdf PlRc4 pipeline stage
- build qpdf object-user maps
- add optimization object-user maps
- add xref entry value component
- add pipeline-backed bit writer
- add qpdf bit stream reader
- add qpdf-compatible flate pipeline
- add buffer and count pipeline stages
- add pipeline lifecycle contract
- *(content)* add qpdf token normalizer
- *(json)* add qpdf stdio side-file adapter
- *(json)* port qpdf JSON handler
- *(json)* port qpdf schema checking
- *(json)* add qpdf parser Reactor
- *(json)* parse qpdf JSON containers
- *(json)* parse qpdf scalar JSON
- *(json)* add qpdf incremental writer
- *(json)* match qpdf tree and blob writing
- *(json)* add qpdf shared containers
- *(json)* add qpdf shared scalar model
- *(content)* add qpdf parser callbacks
- *(object)* add qpdf content object values
- *(tokenizer)* match qpdf inline image scanning
- *(tokenizer)* port qpdf push state machine
- *(nntree)* add typed helpers and migrate consumers
- *(nntree)* port structural auto-repair
- *(nntree)* port mutation and recursive splitting
- *(nntree)* port targeted lookup
- *(nntree)* port bidirectional cursor traversal
- *(pdf-version)* add qpdf-compatible value type

### Fixed

- re-read /Root fresh on every root_handle() call
- remove debug trace print and restore stray-# name sentinel
- preserve stream write policy across rebinds
- release bootstrap xref handle cycles safely
- preserve qpdf provider retry flag when filtering is disabled
- several qpdf job JSON parity gaps found by Codex Review
- drop stale JSON section import
- preserve /EF key bytes and clear DA operands on every operator
- *(xref)* wrap compressed length-target errors and empty-member warnings
- *(xref)* preserve Invalid vs Missing length classification and warning order
- *(object-handle)* stop eagerly resolving array children before checking indirectness
- preserve ObjectHandle errors in comparisons
- *(object-handle)* close Codex-found gaps in the type-check port
- *(object)* align type-check iterators with qpdf
- *(encryption)* preserve qpdf trailer warning offset
- *(encryption)* tolerate malformed trailer IDs like qpdf
- *(encryption)* keep authenticated /ID[0] paired with the file key
- *(check)* omit zero Adobe extension level
- *(linearization)* combine file-size and xref-derived hint count bounds
- *(linearization)* bound hint counts by input size
- *(acroform)* propagate malformed-catalog errors from has_acro_form/acroform_dict
- *(acroform)* accept direct catalog roots
- *(check)* accept direct catalog roots
- *(writer)* preserve direct catalog roots in pclm output
- *(writer)* preserve direct catalog roots in standard rewrites
- *(pages)* route AcroForm consumers and shallow root fallback through root_handle
- *(pages)* accept direct catalog roots
- *(pclm)* propagate PCLm stream-length mode to foreign-copied streams
- *(pclm)* preserve recovered encrypted stream length
- *(pdf)* read extension level from direct root catalog
- *(copy)* keep object_copy::copy_foreign_object crate-private
- *(writer)* retain dictionary children whose null check cannot resolve
- address Codex review findings on qtest three-suites PR
- *(object_handle)* match qpdf's exact createWhat zero-offset condition
- *(check)* never report incorrect-password for hex-key-opened documents
- *(qpdf)* emit encryption report during check
- *(form_field_object_helper_tests)* restore mutation detection in 3 no-op tests
- *(embedded_files)* restore directness guarantee in two migrated tests
- *(json_inspect)* restore mutation detection in outline-repair test
- make checked unparse state invariant explicit
- match qpdf hint damage offsets
- preserve optimization redirect chains
- place private linearized optimization mints before ObjStm
- *(cli)* reject --show-encryption combined with an output file
- *(cli)* resolve 7 --show-encryption dispatch/report bugs found in review
- *(cli)* normalize Windows CRLF in --show-encryption test comparisons, close patch-coverage gaps
- *(qpdf)* align encryption inspection edge cases
- satisfy AcroForm handle lint
- bound startxref recovery search to qpdf tail
- stabilize preserved shared hint aliases
- *(tests)* tokenize brace matching and use word-boundary token checks
- *(tests)* scan the full production region for obsolete renumber tokens
- use canonical null dereference for resurrectable handles
- match canonical trailer key names
- *(nntree)* use a full descendant walk for direct-handle ownership
- *(nntree)* reject foreign handles at insert time
- *(nntree)* validate an existing handle's owner before claiming it
- *(pages)* stop PageWalk::visit_node from calling the legacy terminal-chase API
- *(check)* cover the --no-warn open-failure path, mark the rest as coverage artifacts
- *(tests)* restore key-removal precision lost when migrating fixture
- *(tests)* restore precision lost when migrating fixture to ObjectHandle
- port qpdf library version commands
- *(writer)* correct QPDFWriter.cc line citation for /Extends preservation
- align basic parsing with qpdf stream and ObjStm behavior
- match qpdf show-xref type errors
- normalize rotate route guard line endings
- *(writer)* match qpdf QDF object stream splitting
- *(writer)* route deterministic ID through IdPlan::Deterministic for QDF ObjStm xref streams
- *(writer)* preserve qpdf object-stream mode in QDF
- *(writer)* keep qpdf null visibility across modes
- read linearized IDs from the live trailer
- *(writer)* propagate progress reporter failures
- *(job)* route qpdf usage errors through CLI
- *(job)* reject a present but malformed outputFile in job JSON
- complete qpdf job JSON lifecycle boundaries
- *(qutil)* use stat-based same_file on Unix to avoid opening FIFOs
- validate qpdf job JSON output destinations
- *(job)* reject job JSON keys outside the implemented schema subset
- align qpdf job warning boundaries
- remove page merge raw closure bridge
- preserve canonical page merge identities
- invalidate AcroForm cache after page mutations
- *(page_document_helper)* reject a non-dictionary /Root in get_all_pages
- keep JSON inspection warnings for missing page trees
- *(page_split)* scope suppress_warnings override to a single split_pages call
- *(page_split)* widen cov:ignore ranges to cover trait method boundaries
- address 3 review findings on split-page warning propagation
- propagate split-page warning status
- keep normalized content streams uncompressed
- gate malformed DR fonts in appearances
- reuse plain writer stream output
- *(acroform)* invalidate the shared analysis cache after page insertion
- *(acroform)* invalidate the shared analysis cache on /AcroForm removal
- memoize acroform analysis per pdf
- *(resources)* chase /Resources redirects, defer copy until parse succeeds
- *(resources)* mark the now-unreachable is_form_xobject re-check
- *(resources)* chase Pdf::set_object redirects when locating Form XObjects
- preserve resource ownership on parse failure
- *(page-splice)* distinguish absent /Parent from explicit null in test
- *(inherited-attrs)* restore Pdf::set_object terminal-chain null detection
- *(inherited-attrs)* match qpdf's !isScalar() promotion predicate exactly
- *(inherited-attrs)* reuse Pdf::resolve_to_terminal_ref, stop panicking on /Parent resolution failure
- follow inherited attribute redirect chains
- *(tests)* make the thread_bead_p production-source scan CRLF-safe
- *(thread-bead)* stop panicking on lazy resolution failure, tighten the legacy-route guard test
- *(page-form)* shallow-copy direct /Group too, matching qpdf's unconditional call
- *(page-form)* real test for indirect /Group, drop cutover-legacy calls
- *(page-form)* fix box-key lookup bug, close coverage gaps with real tests
- remove duplicate resolve definition, merge doc content
- *(docs)* repair public doc for the resolve/resolve_object split
- same start/end-block correction for the last two markers
- fix cov:ignore marker line placement, use narrow start/end blocks
- restore honest, narrowly-scoped cov:ignore markers
- *(coverage)* remove unjustified cov:ignore markers, restore honest ones
- remove now-unreachable stream-dict fallback, simplify test
- *(json-inspect)* read stream payload from the canonical raw accessor
- *(reader)* skip recovered-EOL trim after qpdf-style xref reconstruction
- *(inspection)* stop resolving /Contents to print it, keep bare non-stream error
- *(inspection)* treat empty /Filter array as unfiltered, preserve not-found message
- *(inspection)* stop double-trimming encrypted stream content, defer raw-data reads
- *(annotation-flatten)* privatize /XObject per annotation, not eagerly
- simplify canonical appearance placement
- preserve AcroForm fields guard during analysis
- avoid transient page merge orphan warnings
- warn for orphan AcroForm widgets
- preserve qpdf warning for missing Pages
- *(writer)* preserve the original io::Error on a Writer-sink failure
- satisfy direct writer sink lint
- stream non-linearized writer output directly
- restore doctest imports and qpdf citation dropped in filespec split
- clean split filespec documentation
- *(linearization)* gate content normalization by per-stream identity
- fix linearization stream parameter reachability
- align form appearance resources with qpdf
- fix writer reachability after stream refiltering
- *(security)* recover alternate password encodings
- *(security)* keep read passwords as raw bytes
- *(test)* update outline JSON lifecycle caller
- *(test)* follow merged JSON job API
- *(xref)* share bootstrap handle cache
- *(qtest)* batch DecodeParms offset lookups
- *(object-handle)* retain allocated null objects
- *(linearization)* keep catalog in qpdf part four
- *(object-handle)* close canonical regression gaps
- *(linearization)* match qpdf show warning context
- *(xref)* preserve first row offset through recovery
- *(linearization)* match qpdf's single try/catch around readLinearizationData
- *(linearization)* surface show warnings and exit status
- *(reader)* charge the object-stream framing probe's own EOF retry
- *(reader)* retry through EOF when the bounded probe finds a bare dict
- *(reader)* retry object stream framing probes
- *(cli)* route show-object selector overflow through usage_exit
- *(reader)* preserve source extent when a changed node writes back
- *(reader)* only write back changed inherited-attribute nodes
- *(linearization)* avoid unreachable negative extent conversions
- *(linearization)* tolerate missing replacement extents
- *(reader)* clear replacement source extents
- *(reader)* keep deep replacements on canonical handles
- *(streams)* preserve DecodeLevel::None pass-through and address review
- *(qtest)* use pipe stream data for object streams
- *(streams)* reject gated filter data as decoded
- *(attachments)* remove non-qpdf copy summary
- *(attachments)* stream show failures as qpdf warnings
- *(security)* preserve qpdf unicode password bytes
- keep the unknown-crypt-filter warning when a later step fails
- decrypt AES through Pl_AES_PDF instead of a strict one-shot
- retry explicit crypt filter failures like qpdf
- keep preserved orphans out of generated objstms
- align preserve attachment and ObjStm routes
- *(acroform)* make /P removal independent of null-out ordering
- *(acroform)* cover the widget /P null-removal branch with a lib-level test
- *(acroform)* restrict widget /P removal to dangling/null targets only
- *(acroform)* remove stale widget page references
- *(writer)* retain encryption trailer for reused object refs
- *(job)* preserve direct primary AcroForm
- *(page_merge)* decode /T before AcroForm collision comparison
- *(job)* reserve unselected primary AcroForm names
- narrow qpdf time unsafe boundary
- match qpdf local attachment dates
- remove attachment provider preflight open
- *(qpdf-deviation)* strip 5 markers that mis-classified byte-affecting divergences
- *(job)* match qpdf linearization parameter warnings
- *(reader)* avoid double allocation in read_logical_bytes
- preserve page merge carrier remaps
- *(pages)* preserve the type-warning diagnostic on a malformed parent
- *(pages)* fix the depth-boundary off-by-one from the shared attribute walk
- *(cli)* align check linearization status with qpdf
- *(job)* restore the copied N attachment(s) count diagnostic
- *(job)* install the job logger on source before copying attachments
- repair page trees for decoded streams
- close off retry before the new page-tree repair mutation
- *(writer)* snapshot progress after page repair
- match qpdf's early return when no overlay/underlay specs given
- *(overlay)* repair page boxes before placement
- remove stale /AcroForm when no fields survive page selection
- preserve primary catalog and trailer in pages merge
- honor qpdf auto resource scan heuristic
- materialize inherited resources during page extraction
- *(pages)* preserve indirect inherited attribute identity in tree_rebuild
- *(writer)* keep QDF page-tree repair across the ADBE catalog restore
- run QDF page-tree repair before object numbering, not after
- *(writer)* enumerate direct catalog pages through helper
- validate inserted page dictionaries into direct intermediates
- preserve direct page-tree intermediates
- drop preflight /Parent rewrite and mark getAllPages called
- normalize malformed page tree types
- normalize page-tree preflight invariants
- normalize direct and duplicate page-tree kids
- preserve page-tree object identities during splice
- *(job)* preserve raw bytes in verbose diagnostic, make permission test root-safe
- *(job)* reject add_attachments on a PDF without a catalog root
- *(job)* match qpdf's portable NotFound wording on Windows too
- *(job)* match qpdf's empty-batch and file-open diagnostics for add_attachments
- *(job)* forward --static-id to split-pages chunk writers
- *(docs)* resolve split job rustdoc link
- *(docs)* qualify page specs job link
- *(json)* re-export build_acroform_section for parity with sibling builders
- *(json)* preserve raw name bytes in AcroForm JSON output
- *(docs)* keep qpdf classifications terminal
- *(acroform)* gate appearance-stream adjustment on /Resources being a dictionary
- *(docs)* satisfy qpdf module correspondence checker
- *(writer)* preserve linearization stream recovery order
- *(writer)* match qpdf progress accounting for generated objstms
- *(writer)* match qpdf progress event accounting
- *(overlay)* document and prove the copy_foreign_object source lifetime
- *(cli)* remove --show-info/--show-catalog/--show-metadata/--show-outline
- allow JSON jobs through inspection routes
- propagate a stream_position failure instead of assuming offset 0
- correct deferred stream offsets and fatal-error precedence in JSON import
- keep trailer_key_handle, root_ref, and adobe_extension_level live after JSON import
- use cov:ignore-start/end block form for the unreachable Number Err arm
- correct JSONReactor overflow, real-literal, description, and warning-format divergences from qpdf
- *(reader)* match qpdf stream copy null replacement
- *(object-handle)* preserve qpdf non-dictionary diagnostics
- *(object-handle)* align dictionary accessors with qpdf
- *(object-handle)* resolve nested merge resources values
- *(flatten)* gate widget default resources by field association
- *(acroform)* update every duplicate page occurrence's direct widget /P
- preserve direct annotation and widget handles
- *(flatten)* resolve widget appearance before skip
- *(flatten)* interleave source/destination category resolution, mark dirty before the fallible merge
- *(flatten)* resolve DR merge lazily and only the categories it touches
- *(flatten)* privatize an indirect appearance /Resources before merge
- *(flatten)* merge widget resources through object handles
- *(acroform)* maintain field cache incrementally
- *(overlay)* finalize addAndRenameFormFields per placement, not per page
- *(acroform)* freeze qpdf field rename cache
- *(acroform)* sync /AS for a direct merged checkbox field/widget
- *(acroform)* match qpdf's DR-merge gating and /DA decode step
- *(acroform)* apply inherited-default override on terminal fields
- *(acroform)* preserve field-tree copy compatibility
- *(acroform)* decode field names and round reals to qpdf precision
- *(reader)* mirror replace_object_handle's promotion precondition in remove_object_handle
- *(annotations)* drop a direct annotation with an unusable legacy-bridge appearance
- *(annotations)* preserve direct annotation handles
- *(resources)* preserve unresolved veto state
- *(resources)* veto pruning for unresolved form names
- *(signatures)* treat an indirect zero SigFlags as a real change
- *(signatures)* remove null-valued /Sig field keys, don't over-report SigFlags change
- preserve field identities in signature traversal
- move signature disabling to live handles
- *(acroform)* skip orphan-widget fallback when /AcroForm lacks /Fields
- align acroform analysis with qpdf depth guards
- fix qpdf oracle test clippy condition
- *(json)* don't drop the fabricated pagelabels entry for a zero-page document
- *(json)* match qpdf pagelabels output
- *(acroform)* share and lazily build the field-association map
- *(acroform)* use direct widget field for appearances
- don't consume an /Fxo name for a skipped annotation
- keep annotation resource merge on refs-only route
- defer annotation rectangle validation
- bridge direct annotation appearance holders
- keep annotation flattening on canonical route
- align page label null and tree warning parity ([#854](https://github.com/fulgur-rs/flpdf/pull/854))
- *(xref)* overwrite reentrant object stream member cache ([#853](https://github.com/fulgur-rs/flpdf/pull/853))
- *(writer)* align generated xref-stream serialization ([#848](https://github.com/fulgur-rs/flpdf/pull/848))
- route direct content streams through ObjectHandle ([#845](https://github.com/fulgur-rs/flpdf/pull/845))
- *(xref)* forward trailer diagnostics on parse_xref_table's error paths
- *(xref)* surface trailer dictionary parser diagnostics as qpdf does
- *(parser)* emit qpdf's duplicated-key warning from the legacy dictionary parser
- preserve parsed qpdf ownership context
- align array ownership with qpdf
- *(json)* chase set_object reference redirects in document JSON entries
- match qpdf JSON stream depth and error mapping
- preserve qpdf JSON dictionary key write chunks
- route page content decoding through ObjectHandle ([#812](https://github.com/fulgur-rs/flpdf/pull/812))
- *(qdf_fix)* mirror qpdf raw XRef/ObjStm scan, exact xref-line stop, and reject ObjStm-typed /Length holders
- *(qdf_fix)* match oracle on XRef-stream truncation, trailing garbage, and generation
- support object-stream and cross-reference-stream QDF input
- *(qpdf)* align xref tombstone lifetime
- *(qpdf)* clarify xref tombstone clear timing
- *(qpdf)* align xref tombstone lifetime
- *(qpdf)* preserve effective xref replacements
- *(qpdf)* retain cache-only replacement boundary
- *(pages)* use stable direct object identity lookup
- *(outline)* normalize cursor before identity/nullness checks (PR #796 codex round-3)
- *(outline)* chase set_object redirects and direct-handle cycles (PR #796 codex round-2)
- *(outline)* use qpdf's null-excluding hasKey for /Title,/Count,/Dest gates
- *(json-inspect)* dereference outline /Dest before JSON conversion
- *(outline)* chase a set_object redirect chain in legacy /Dests lookup
- *(reader)* drop a private intra-doc link from a public method's doc
- *(object-handle)* reject a direct reserved value in direct_value_clone
- *(object-handle)* reject a direct reserved child during materialize
- *(object-handle)* preserve reserved sentinel across shallow_copy
- *(object-handle)* stop rejecting indirect reserved children as writer errors
- *(nntree)* reject foreign Pdf for handle trees
- *(nntree)* preserve lower-layer cursor surface
- *(writer)* mark initial provider pipe retryable
- *(writer)* honor live trailer ID and name order
- *(writer)* remap canonical trailer entries
- *(reader)* preserve canonical set_object replacements
- *(reader)* resolve trailer-only references before enumeration
- *(reader)* carry candidate xref tombstones
- *(reader)* filter tombstoned entries during xref recovery
- *(reader)* carry loaded xref tombstones into resolver
- *(reader)* preserve deleted object-number tombstones
- *(object-handle)* release borrow before reference mapping
- *(object-handle)* report rejected direct cycles
- *(object-handle)* reject multi-hop direct array cycles
- *(reader)* preserve strict stream warning offsets
- *(stream)* scope saturation warnings to consuming keys
- *(stream)* warn on qpdf integer saturation
- *(stream)* validate filter factories before decode parms
- *(reader)* retain lift depth guard for nulls
- *(object)* keep lifted null handles contextless
- *(qtest)* align handle comparison with qpdf
- *(object-handle)* preserve array bounds warnings
- *(object-handle)* document array mutation boundaries
- use canonical decoded page streams
- *(ci)* prevent resolver and writer stack failures
- *(reader)* preserve qpdf stream header offsets
- *(reader)* enlarge Windows resolver stack
- *(reader)* size Windows resolver fiber for warnings
- *(reader)* grow stack before stream length resolution
- *(reader)* attribute empty object warnings
- *(reader)* retain object identity on parser warnings
- *(reader)* retain offsets on stream warnings
- *(page-combine)* preserve wrapped auth errors
- preserve encrypted auth classification after repair
- *(qtest)* match metadata error diagnostics
- *(reader)* preserve deep stream replacement identity
- *(reader)* avoid reconciling lazy source snapshots
- *(reader)* finish canonical enumeration review fixes
- *(reader)* complete canonical object enumeration
- *(reader)* enumerate top-level replacement targets
- *(reader)* align canonical object enumeration with qpdf
- *(pages)* guard direct page-tree cycles
- guard canonical page repair aliases and cycles
- *(reader)* hide unresolved registry placeholders from live refs
- *(nntree)* prepare dangling refs before split preflight
- *(nntree)* bind cursors and preflight canonical limits
- complete canonical NNTree review follow-ups
- normalize canonical dictionary aliases before collection
- preserve canonical dictionary keys across bridges
- migrate stacked consumers to canonical dictionary keys
- address canonical mutation feedback
- auto-repair canonical number-tree kids
- match qpdf number-tree read tolerance
- match qpdf number-tree read tolerance
- match qpdf collision-time alias snapshots
- freeze overlay resource name pools
- invalidate stale overlay resource aliases
- match qpdf overlay resource name scope
- *(reader)* align canonical stream recovery with qpdf
- port canonical stream recovery scan
- reconcile qpdf writer API after rebase
- match qpdf writer xref result contract
- preserve plain free xref generations
- opt out plain emitter metadata policy
- preserve full rewrite metadata policy
- match qpdf cleartext metadata filters
- preserve donor metadata encryption policy
- complete qpdf content stream parity
- normalize qdf page content streams
- apply qpdf qdf stream defaults
- preserve qpdf writer decode defaults
- make qpdf writer placeholders explicit
- keep V=5 truncation on reader auth path
- *(json)* honor qpdf stream decode levels
- keep qpdf module classification on one line
- reject predictors on non-codec filters
- *(xref)* trust resolved indirect stream lengths
- rebase bootstrap object stream parse diagnostics
- stop bootstrap object streams after member parse errors
- use live parser for bootstrap object streams
- recover bootstrap object stream members
- resolve bootstrap type-2 object streams
- report absolute bootstrap parse offsets
- revalidate xref size after reconstruction
- align xref recovery cache with qpdf
- reuse hybrid xref bootstrap cache
- reuse candidate xref bootstrap cache
- resolve indirect xref size on active path
- resolve indirect xref size during recovery
- *(xref)* preserve first valid recovered trailer
- remove obsolete xref recovery state
- preserve candidate xref diagnostic order
- keep parser docs valid outside tests
- align damaged xref recovery with qpdf ObjStm behavior
- *(linearization)* satisfy review quality gates
- *(linearization)* splice hint stream from single pass
- *(docs)* qualify recovered object handle link
- *(reader)* enumerate recovered xref objects
- *(reader)* route recovered state through public paths
- *(reader)* sync recovered xref before mutations
- *(reader)* preserve qpdf recovery fallbacks
- synchronize legacy state after xref recovery
- oracle-match corrections from Codex review (C1/C2/C3/C4/C6)
- *(xref)* require type on hybrid xref streams
- *(object)* propagate the clamp-warning sink failure try_get_int_value_as_int's doc claimed it couldn't
- *(object)* propagate live resolution failures from warnIfPossible
- *(linearization)* match qpdf pass1 stdio lifecycle
- *(linearization)* match qpdf pass1 boundaries
- *(linearization)* satisfy pass1 clippy gate
- *(reader)* avoid duplicate object warning offsets
- *(reader)* preserve object warning prefix syntax
- *(check)* preserve terminal repair warnings
- *(check)* propagate warning logger failures
- *(reader)* route warnings before terminal open errors
- *(reader)* format warning locations like qpdf
- *(logger)* normalize standard output streams
- *(stream-filter)* correct the SF_Crypt citation and re-measure the mutation map
- *(stream-filter)* keep every /DecodeParms key on a Crypt stage
- *(object)* keep a promoted stream's dictionary private again
- *(object)* refuse to shallow-copy a stream, matching QPDF_Stream::copy
- *(object)* share a promoted stream's dictionary instead of privatizing it
- *(object)* return the canonical terminal handle instead of a copy
- *(writer)* rebuild null-replaced source ObjStm
- *(writer)* rebuild deleted source ObjStm placeholders
- *(engine)* retain factory rustdoc links
- *(object_handle)* attach children after terminal replacement
- *(object_handle)* disconnect shared values like qpdf
- *(page_extract,page_merge)* delegate target construction to Pdf::empty()
- fix filespec payload from lazy original source
- distinguish destroyed handles from null
- align qpdf header validation
- *(parser)* match qpdf reference diagnostics
- *(parser)* use qpdf-style live frame stack
- *(parser)* scope live input conversion by target width
- *(writer)* match qpdf AES data key length
- *(linearization)* pin the hint stream's AES IV across the convergence loop
- *(linearization)* replace shape-enumeration with a generic /Extensions indirect-ref walk
- *(linearization)* also reject a nested indirect /ADBE, not just top-level
- *(linearization)* cov:ignore catalog_extensions_is_indirect's defensive guards
- *(linearization)* inject /Extensions /ADBE /ExtensionLevel for V5 encryption
- *(linearization)* replace vacuous hint-stream ciphertext check with a falsifiable one
- *(linearization)* cov:ignore the V5 reopen failure-only panic branches
- *(linearization)* port --cleartext-metadata exemption to the linearized writer
- *(linearization)* collapse encrypt-skip nested ifs, cov:ignore phantom-uncovered lines
- *(linearization)* pin exact byte spacing of /Encrypt in trailer test
- *(linearization)* move cov:ignore markers inline (patch-coverage keys off the code line, not a preceding comment line)
- *(linearization)* avoid the literal cov:ignore token in a doc comment
- *(object_handle)* defer Sig+ByteRange detection to the loop's own key
- *(object_handle)* apply Sig+ByteRange hex-string case and fix refiltered ordering
- *(object_handle)* correct doc nits in unparse_stream_body_qdf
- *(object_handle)* add ObjectHandle::unparse_stream_body_qdf
- *(object_handle)* address review findings on 26ebf6af
- *(object_handle)* handle Stream self in unparse_stream_body
- *(object_handle)* address review findings on 275dad04
- *(object_handle)* correct unparse_object doc claims, pin boundary cases
- *(resolver)* report getLastOffset and make the stream allocation fallible
- *(resolver)* finish the pipeline after every failure, and seek before allocating
- *(writer)* use qpdf's static AES initialization vector
- *(pipeline)* put the AES module's qpdf classification on one line
- *(resolver)* report a malformed object's position in the file
- *(resolver)* let a direct value end the input, as the stream path does
- *(resolver)* grow the stack on a chained `/Length` instead of aborting
- *(resolver)* raise the body parse's own diagnostics as warnings
- *(resolver)* validate a declared /Length before allocating it
- *(resolver)* keep the D4 classification on one line
- *(resolver)* use is_multiple_of in the reluctant-reader fixture
- *(resolver)* repair the CI doc gate, prune 20 redundant bounds, and correct four claims
- *(fuzz)* repair the fuzz target the `Arc<[u8]>` change broke, and correct four ledger claims
- drop beads issue IDs from user-facing help and error text
- match qpdf doListAttachments in --list-attachments
- resolve /DecodeParms values only for filters that read them
- apply codec prefix decode params outside debug_assert (flpdf-4rfl)
- track direct handle containment owners ([#623](https://github.com/fulgur-rs/flpdf/pull/623))
- *(filespec)* align factory ownership with qpdf ([#622](https://github.com/fulgur-rs/flpdf/pull/622))
- *(flpdf)* address Codex post-merge findings on PR #613 (flpdf-9ctq) ([#614](https://github.com/fulgur-rs/flpdf/pull/614))
- *(reader)* don't charge a stream dictionary its own inline-nesting level
- *(reader)* decrypt native-parsed strings at handle population, not just on the legacy resolve() path
- make the ar_archive_writer MSRV pin an active resolver constraint
- *(flpdf)* preserve content-token objects passed to set_object
- *(flpdf)* reset parsed offset when disconnecting a handle
- *(flpdf)* reset parsed offset when a handle is marked missing
- *(flpdf)* stop ObjectHandle Debug from recursing through indirect cycles
- *(flpdf)* break Rc reference cycles between resolved indirect handles
- *(reader)* memoize trailer_handle for canonical identity across calls
- *(reader)* address review findings in the materialization bridge
- *(parser,reader)* resolve two code-quality Minor findings
- *(reader)* fall back to lift when the native bounded window is insufficient
- *(reader)* bound lift/lift_to_handle recursion depth, fix test docstring overclaim
- *(reader)* correct qpdf citation path, record Send/Sync auto-trait deviation
- *(object_handle)* is_null must not assume null for unresolved indirect handles
- *(object_handle)* cover the zero-offset boundary, drop stale dead_code on Repr
- *(object_handle)* correct QPDFValue.hh citation for set-once offset guard
- *(object_handle)* satisfy qpdf-module-docs check, derive Debug on handle types
- *(object_handle)* move Rc<RefCell> deviation note to a plain comment
- *(writer)* escape non-QDF dictionary keys
- *(xref)* honor leading PDF header origin
- *(xref)* scope qpdf header validation to repair
- *(qtest)* close final driver parity gaps
- *(xref)* allow empty reconstructed xref
- *(filters)* avoid strict decode data cloning
- *(qtest)* preserve failed repair diagnostics
- *(reader)* retry bounded stream offset parsing
- *(qtest)* preserve bounded recovery event ordering
- *(qtest)* preserve downstream cleanup boundary
- *(qtest)* preserve multistage recovery order
- *(qtest)* preserve recovery output event order
- *(filters)* replay warnings after decode errors
- *(qtest)* preserve stream diagnostic order
- *(qtest)* recover partial stream decode output
- *(qtest)* derive stream warning offsets from parser
- *(json)* retain oversized stdio tails
- *(json)* match stdio buffered write boundaries
- *(json)* preserve stdio interrupted writes
- *(pipeline)* match qpdf interrupted writes
- *(json)* buffer file output and refresh fuzz lock
- *(json)* preserve raw PDF write units
- *(json)* match qpdf pipeline write boundaries
- *(pipeline)* integrate byte-exact errors after rebase
- *(json)* match qpdf dictionary key writes
- *(filters)* construct every decode pipeline before decoding any stage
- satisfy stable Rust clippy
- preflight stream codec pipelines
- *(resources)* avoid cloning borrowed operands
- *(resources)* preserve replacements before inline image EOF
- *(resources)* preserve XObject encounter order
- *(resources)* avoid redundant callback clones
- *(resources)* address review findings
- *(resources)* align qpdf edge contracts
- address final stream filter review
- surface flate warnings during checks
- reject unreported flate warnings
- preserve RC4 stream allocations
- address PlRc4 review findings
- mirror qpdf pipeline error propagation
- align flate dictionary timing with qpdf
- complete flate streaming state semantics
- *(cli)* tolerate non-stream page contents
- *(cli)* normalize indirect page content streams
- *(tokenizer)* mirror qpdf constructed tokens
- *(json)* match qpdf lazy object failure prefix
- *(json)* match qpdf side-file finish semantics
- *(json)* make stdio adapter writes retry-safe
- *(json)* preserve raw dictionary key order
- *(json)* preserve side-file error context
- *(json)* match qpdf file-mode failure boundaries
- *(json)* write file payloads incrementally
- *(json)* preserve decoded payloads and verify output handles
- *(json)* normalize emitted stream dictionaries
- *(json)* reject output aliases of input
- *(json)* preserve empty qpdf object map shape
- *(json)* preserve PDF real number tokens
- *(json)* break recursive handler ownership cycles
- *(json)* preserve validation diagnostic bytes
- *(json)* refresh active recursive snapshots
- *(json)* re-read live container callbacks
- *(json)* match qpdf handler ownership and live lookup
- *(json)* make handler dispatch live and cycle-safe
- *(json)* allow shared callback reentry
- *(json)* support recursive handler graphs
- *(json)* preserve parser diagnostic bytes
- *(json)* retry interrupted parser reads
- *(json)* parse readers incrementally
- *(json)* match qpdf low surrogate sentinel
- *(json)* batch blob base64 writes
- *(json)* preserve Base64 tails across writes
- *(json)* match qpdf blob callback boundaries
- *(json)* observe live writer mutations
- *(json)* write dictionaries from live entries
- *(json)* release array borrow before callbacks
- *(json)* stream blob base64 output
- *(json)* allow dictionary mutation during iteration
- *(json)* preserve NaN sign
- *(json)* match qpdf special real values
- *(parser)* count dictionary close in recovery streak
- *(parser)* recover malformed content like qpdf
- *(parser)* remove remaining pull scanners
- *(nntree)* attribute search errors to root
- *(nntree)* preserve split invariants
- *(json)* preserve indirect names holder chains
- *(nntree)* enforce helper boundaries
- *(nntree)* attribute deep lookup errors
- *(nntree)* harden indirect tree updates
- *(nntree)* preserve NUL in PDFDocEncoding keys
- preserve compressed object warnings
- preserve tokenizer review parity
- address tokenizer review feedback
- match qpdf JSON name projection
- preserve integer tokenizer diagnostics
- parse objects through qpdf-shaped tokens
- *(writer)* derive xref form from final object placement
- *(writer)* enforce plain pipeline invariants
- *(writer)* exclude deleted preserve fallback refs
- *(writer)* exclude removed and structural sources
- *(writer)* preserve legacy routing intent
- *(writer)* repair unparseable headers for plain xref streams
- *(writer)* enforce plain stream plan floors
- *(writer)* validate plain write plan consistency
- *(writer)* preserve plain xref entry bounds
- *(writer)* validate classic xref layouts
- preserve previous xref diagnostics
- preserve lazy stream recovery diagnostics
- keep strict recovery terminators line-anchored

### Other

- remove redundant bit writer wrapper
- remove stale dead_code allowances
- satisfy clippy in bootstrap cleanup coverage
- cover bootstrap cache cleanup branches
- update JSON route contract
- satisfy strict lint boundaries
- remove obsolete JSON test bridges
- migrate JSON section fixture to handles
- exclude unreachable xref architecture branches
- finish patch coverage guards
- cover xref and recovery boundaries
- exercise handle-native edge paths
- cover final object handle routes
- account for qpdf raw pipe coverage terminator
- exercise passwordFile CRLF first-line stripping
- make job JSON coverage gate deterministic
- cover remaining job JSON continuations
- close job JSON coverage gaps
- cover public job lifecycle paths
- cover job JSON output and lifecycle branches
- cover full job JSON handler dispatch
- fix job JSON rustdoc link
- *(writer)* emit linearization IDs from handles
- *(routes)* normalize included source line endings
- *(reader)* classify validated encryption snapshot guard
- *(reader)* close handle route coverage gaps
- *(reader)* cover handle cache and encryption branches
- *(reader)* keep cache and inspection routes on handles
- cover malformed object stream member
- cover handle parser error route
- keep parser results on ObjectHandle
- make ObjectHandle route guard line-ending agnostic
- align object comparison with qpdf array resolution
- serialize ObjectHandle values without materialize
- *(object)* cover remaining type-check paths
- *(object)* cover qpdf type-check branches
- *(qtest)* add type-check accessor red tests
- *(qtest)* pass object-handle-api suite
- Merge pull request #1348 from fulgur-rs/feature/flpdf-25kg-2-5-6-object-handle-api
- *(trailer)* cover direct-root PCLm route
- *(trailer)* route production consumers through handles
- *(qpdf)* keep signature module classified
- *(signature)* move mutation APIs to qpdf owners
- *(xref)* keep bootstrap ObjStm members as handles
- *(writer)* move PCLm emission to ObjectHandle
- Merge pull request #1342 from fulgur-rs/feature/flpdf-s9b0-default-dct-eoi-limitation
- *(object-handle)* cover the pclm_mode() trait default
- *(merge)* tighten provider lifetime and immediate-copy wording
- *(merge)* document provider stream source lifetime
- *(resource-pruning)* cover the free-entry gap branch in build_pdf
- *(resource-pruning)* point the page-local fixture at its own resource
- *(resources)* move pruning policy to job owner
- *(copy)* add # Errors section to the newly-public copy_foreign_object
- *(page-form)* document unreachable copy guard
- *(copy)* remove raw preclosed copier route
- *(reader)* remove duplicate/stale content from replace_object's doc
- *(reader)* fix public replacement links
- *(reader)* expose canonical replace_object
- split subset pruning from writer reachability
- move outline destination remap into job
- simplify PCLm null visibility call sites
- separate canonical null classification from raw writer visibility
- remove overlay annotations bridge
- retire legacy route contract tests
- normalize route contract line endings
- cover malformed object stream metadata
- cover canonical resolver migration branches
- remove reader legacy object resolution bridge
- resolve extension level through handles
- guard reader legacy bridge removal
- strengthen inherited page attribute assertions
- migrate page mutation routes
- migrate inherited page attribute routes
- tighten get-all-pages route coverage
- assert directness, not just dict-ness, for surviving direct /Pages nodes
- migrate page document get-all-pages routes
- make add-page route contract CRLF-safe
- migrate page document add-page routes
- migrate page object helper routes to handles
- inspect merged fonts through ObjectHandle
- format direct value helpers
- preserve direct form field values in assertions
- strengthen form field handle assertions
- migrate form field helper tests to handles
- migrate reader tests to canonical handles
- make tree rebuild route contract CRLF-safe
- migrate tree rebuild tests to handles
- migrate page extraction tests to handles
- use boolean assertions for embedded files
- consolidate embedded files legacy routes
- migrate embedded files direct routes
- consolidate json inspect handle routes
- migrate json inspect routes to handles
- consolidate resolver handle route migrations
- migrate nested AP resolver to handles
- migrate resolver input failure to handle ([#1300](https://github.com/fulgur-rs/flpdf/pull/1300))
- migrate resolver EOF stream framing to handles ([#1299](https://github.com/fulgur-rs/flpdf/pull/1299))
- migrate reluctant resolver input to handle
- migrate stream recovery source seek to handle
- migrate stream recovery diagnostics to handles
- migrate malformed stream differential to handle
- migrate stream recovery scan tests to handles
- migrate basic resolver stream recovery to handles
- migrate stream-length warning tests to handles
- migrate resolver header mismatch cache to handle
- migrate resolver parser recovery to handles
- migrate resolver shared helpers to canonical resolution
- migrate resolver framing boundary to handle
- migrate live dictionary resolver differential to handle
- migrate resolver malformed-dictionary case to handle ([#1286](https://github.com/fulgur-rs/flpdf/pull/1286))
- migrate resolver large-buffer test to canonical handle ([#1285](https://github.com/fulgur-rs/flpdf/pull/1285))
- migrate resolver clean long tests to canonical handles ([#1284](https://github.com/fulgur-rs/flpdf/pull/1284))
- guard reentrant resolver routes
- migrate reentrant resolver cases to handles
- guard indirect-length resolver routes
- migrate indirect-length resolver tests to handles
- guard resolver cache identity routes
- migrate resolver cache identity cases to handles
- guard resolver tombstone routes
- migrate resolver tombstone cases to handles
- guard resolver retry routes
- migrate resolver retry cases to handles
- guard resolver null boundary routes
- migrate resolver null boundaries to handles
- guard resolver enumeration routes
- migrate resolver enumeration cases to handles
- migrate resolver rewrite tests to canonical handles ([#1276](https://github.com/fulgur-rs/flpdf/pull/1276))
- enforce resolver recovery handle route
- migrate resolver recovery checks to handles
- inspect resource pruning with handles ([#1274](https://github.com/fulgur-rs/flpdf/pull/1274))
- use predicate assertion for null page
- enforce page merge handle route
- inspect page merges with handles
- migrate Filespec helpers to handles ([#1272](https://github.com/fulgur-rs/flpdf/pull/1272))
- inspect outline extraction with handles ([#1271](https://github.com/fulgur-rs/flpdf/pull/1271))
- enforce thread bead handle route
- inspect thread beads with handles
- inspect struct-tree extraction with handles ([#1269](https://github.com/fulgur-rs/flpdf/pull/1269))
- migrate structure tree snapshots to handles ([#1268](https://github.com/fulgur-rs/flpdf/pull/1268))
- *(writer)* remove legacy renumber snapshots ([#1267](https://github.com/fulgur-rs/flpdf/pull/1267))
- *(resolver)* cover damaged warning context
- *(qtest)* complete foreign copy test 25 route
- cover reserved handle replacement and driver route
- migrate qtest test 24 to reserved handles
- migrate page label fixtures to handles
- restore set_object/delete_object regression coverage in a dedicated file
- keep object parity coverage canonical
- format qtest route contract
- align qtest resource route contract
- cover conservative subset resolve failure
- align attachment GC fixtures with qpdf graphs
- migrate subset reachability to ObjectHandle
- guard subset reachability legacy route removal
- exclude declaration-only reference chain module
- cover typeless structure kid route
- migrate structure page consumers to ObjectHandle
- guard structure page route removal
- account for recursive coverage mapping
- cover malformed outline routes
- clarify outline walker coverage comment
- format outline route tests
- prove outline destination handle identity
- migrate outline destination remap to ObjectHandle
- guard outline destination legacy route removal
- Merge pull request #1242 from fulgur-rs/feature/flpdf-0x3t-hint-offset
- ignore unreachable hint error arm
- account for defensive hint offset branches
- *(optimization)* mark the redirect-chain rewrite as a qpdf-deviation
- pin private optimization mint linearization order
- Merge pull request #1236 from fulgur-rs/feature/flpdf-hn1g-12-drop-membership
- Merge pull request #1234 from fulgur-rs/feature/flpdf-25kg-4-10-encryption-inspection
- *(engine)* mark diagnostic panic arm cov:ignore in the new regression test
- *(job)* mark diagnostic panic arms cov:ignore in the raw-key regression test
- cover AcroForm handle error branches
- remove unreachable AcroForm option guards
- cover AcroForm handle mutation route
- migrate AcroForm helper resolution to handles
- guard AcroForm handle resolution route
- remove non-qpdf resource callback scanner
- cover malformed resource ID callback
- simplify content parser error forwarding
- move resource callbacks to ObjectHandle
- *(nntree)* restore cross-Pdf ownership regression coverage
- cover NNTree root ownership
- cover NNTree PDF ownership boundary
- remove NNTree raw compatibility route
- cover signature field traversal with kids
- cover handle-based signature no-op branches
- migrate signature consumers to ObjectHandle
- guard final legacy object route removal
- keep content parser events as ObjectHandle
- Merge pull request #1220 from fulgur-rs/feature/flpdf-egzr-3-2-8-9-number-tree-handle
- sync with main for accumulated fixes
- remove obsolete raw catalog renumbering
- group resurrectable walk state
- walk linearization null references with handles
- document coverage mapping for handle walk
- walk linearization reachability with handles
- *(nntree)* cover the direct-value ownership rejection branch
- migrate NameTree to ObjectHandle
- sync with main for accumulated fixes
- sync with main for accumulated fixes
- sync with main for accumulated fixes
- sync with main for accumulated fixes
- sync with main for accumulated fixes
- sync with main for accumulated fixes
- sync with main for accumulated fixes
- Merge pull request #1209 from fulgur-rs/feature/flpdf-egzr-3-2-8-document-flatten-fixture
- migrate document flatten fixture
- migrate unselected appearance fixture
- migrate inline appearance resource fixture
- migrate non-scalar array resource fixture
- migrate type mismatch resource fixture
- migrate array resource dedup fixture
- Merge pull request #1201 from fulgur-rs/feature/flpdf-egzr-3-2-8-missing-array-category-tests
- Merge pull request #1200 from fulgur-rs/feature/flpdf-egzr-3-2-8-array-merge-failure-tests
- *(page_annotation_flatten)* strengthen the array-merge-failure dirty/identity assertions
- migrate partial array merge failure fixture
- migrate indirect array resource fixture to handles
- update resource route contract boundary
- Merge pull request #1198 from fulgur-rs/feature/flpdf-egzr-3-2-8-remove-holder-redirect-deviation
- Merge pull request #1197 from fulgur-rs/feature/flpdf-n9t0-14-library-version
- migrate malformed resource fixture to handles
- Merge pull request #1193 from fulgur-rs/feature/flpdf-egzr-3-2-8-indirect-appearance-resources-tests
- Merge pull request #1192 from fulgur-rs/feature/flpdf-n9t0-13-basic-parsing
- account for qtest pipeline coverage artifacts
- cover qpdf basic parsing writer branches
- migrate direct stream resource fixture to handles
- migrate orphan resource skip fixture to handles
- migrate indirect resource fixture to handles
- keep NeedAppearances route guard boundary stable
- remove malformed contents qpdf deviation
- remove malformed NeedAppearances qpdf deviation
- migrate direct NeedAppearances fixture to handles
- migrate indirect page rotate fixture to handles
- reject materialize in empty flatten route guard
- sync annotation modes stack base
- sync annotation modes stack base
- migrate annotation mode assertions to handles
- Merge pull request #1180 from fulgur-rs/feature/flpdf-egzr-3-2-8-page-annotation-resources-tests
- *(page_annotation_flatten)* reject materialize() in the resource route guard
- sync page annotation stack base
- *(page_annotation_flatten)* reject materialize() in the route guard
- migrate annotation removal assertion to handles
- *(rotate)* reject materialize() in the mutation route guard
- migrate rotate fixture mutations to handles
- *(rotate)* reject materialize() in the annotation route guard
- migrate rotate annotation tests to handles
- *(rotate)* verify /Rotate removal strictly, and reject materialize() in the flatten route guard
- migrate flatten rotate tests to handles
- migrate rotate post-apply tests to handles
- migrate inherited rotate tests to handles
- Merge pull request #1170 from fulgur-rs/feature/flpdf-egzr-3-2-8-rotate-clamp-tests
- Merge pull request #1171 from fulgur-rs/feature/flpdf-egzr-10-xref-streams
- resolve indirect pagebox values
- migrate rotate pagebox tests to handles
- harden page split route guard
- migrate page split tests to handles
- migrate page specs tests to handles
- Merge pull request #1164 from fulgur-rs/feature/flpdf-25kg-6-1-1-deterministic-id
- Merge pull request #1163 from fulgur-rs/feature/flpdf-egzr-3-2-8-attachments-tests
- migrate attachment job tests to handles
- remove filespec raw stream test route
- Merge pull request #1160 from fulgur-rs/feature/flpdf-egzr-3-2-8-embedded-files-tests
- remove embedded files raw test route
- Merge pull request #1156 from fulgur-rs/feature/flpdf-egzr-3-2-6-35-inherited-resources
- remove legacy page content holder routes
- Merge pull request #1151 from fulgur-rs/feature/flpdf-egzr-3-2-6-page-content-bytes
- use canonical page contents handles
- resolve empty page tree through handles
- resolve xobject resources through handles
- resolve copied annotations through handles
- resolve flatten rotation boxes through handles
- resolve form placement properties through handles
- Merge pull request #1142 from fulgur-rs/feature/flpdf-egzr-3-2-8-json-sections
- route JSON sections through qpdf helpers
- migrate AcroForm field pruning to handles
- Merge pull request #1132 from fulgur-rs/feature/flpdf-egzr-8-5-job-json-validation
- Merge pull request #1129 from fulgur-rs/feature/flpdf-egzr-8-2-qpdfjob-helper
- cover qpdf job boundary guards
- escape qpdf job paths in JSON
- remove page resources object projection
- cover canonical page dictionary helper
- migrate page extract helpers to handles
- harden overlay_appearance_stream raw-route guard with general markers
- remove raw overlay appearance fixtures
- migrate page closure to object handles
- Merge pull request #1121 from fulgur-rs/feature/flpdf-f12x-acroform-cache-invalidation
- Merge pull request #1120 from fulgur-rs/feature/flpdf-egzr-3-2-8-6-page-merge-canonical
- Merge pull request #1118 from fulgur-rs/feature/flpdf-d65q-page-merge-gaps
- Merge pull request #1116 from fulgur-rs/feature/flpdf-ud7r-recovery-diagnostic
- *(page_split)* resolve remaining coverage gaps in warning-sink test scaffolding
- cover the RecordingWarningSink write path with an unsuppressed source
- mark split helper coverage boundary
- cover split annotation copy boundary
- cover split warning cache boundary
- route page merge through ObjectHandle copy
- remove legacy resource holder redirect case
- migrate resource pruning form prepass to handles
- execute duplicate page shape assertion
- migrate page splice coverage to object handles
- remove inherited attribute redirect bridge
- migrate optimization maps to object handles
- exclude recursive closing-line coverage artifact
- document LLVM direct-kid coverage attribution
- cover inherited attribute handle branches
- migrate inherited page attributes to handles
- remove thread bead raw snapshots
- *(thread-bead)* reuse Pdf::resolve_to_terminal_ref instead of a duplicate chase
- cover bounded thread handle chains
- migrate thread bead production to object handles
- Merge origin/main into feature/flpdf-egzr-3-2-8-page-form-objecthandle
- cover renamed canonical resolver paths
- pin removal of legacy handle aliases
- remove legacy object handle API aliases
- make the resolve() route-contract test verify resolve() itself
- exclude uncovered indirect group characterization
- cover renamed raw resolve paths
- restore qpdf resolve name for handles
- update trailer handle references
- expose the trailer through the qpdf handle name
- Merge pull request #1092 from fulgur-rs/feature/flpdf-egzr-3-2-8-legacy-object-removal
- Merge pull request #1091 from fulgur-rs/feature/flpdf-c2oc-show-npages
- Merge pull request #1090 from fulgur-rs/feature/flpdf-3yn9-38-remove-name-tree-dests
- cut over page coalescing to object handles
- make stream filters ObjectHandle-native
- migrate CLI inspection consumers to ObjectHandle
- normalize page route census line endings
- scope validated page handle guards
- scope unreachable resource fallback
- mark unreachable resource fallback
- cover page flatten defensive branches
- migrate page annotation flattening to handles
- cover orphan warning sink failure
- cover nested trailer renumbering
- move renumbering under writer module
- correct free-row exclusion claim in object-stream Generate planner
- cover remaining ObjStm planner paths
- cover ObjStm planner edge cases
- split ObjStm responsibility modules
- fix stale rotate() normalization claim in page_object_helper.rs
- split qpdf page rotation responsibilities
- align annotation helper module path
- move writer emission into writer boundary
- cover direct writer sink branches
- require direct non-linearized writer output
- cover moved attachment job boundary
- fix split filespec rustdoc links
- split filespec and embedded file helpers
- require split filespec helper boundaries
- remove legacy form font metrics renderer
- *(linearization)* mark reflowed call terminator as llvm-cov artifact
- *(linearization)* cover content-normalization gate in body emission
- document defensive coverage boundary
- cover stream refilter probe paths
- Merge pull request #1071 from fulgur-rs/feature/flpdf-3yn9-30-qpdf-appearance
- cover appearance resource branches
- cover AcroForm appearance resource branches
- Merge pull request #1068 from fulgur-rs/feature/flpdf-3yn9-26-encryption-module-tree
- *(encryption)* restore rationale comments dropped during the module move
- cover encryption state error paths
- *(encryption)* [**breaking**] align encryption module tree with qpdf
- remove linearization xref stream alias
- Merge pull request #1065 from fulgur-rs/feature/flpdf-3yn9-25-page-annotation-enum
- [**breaking**] remove page annotation aggregate route
- Merge pull request #1063 from fulgur-rs/feature/flpdf-214j
- *(linearization)* delete genuinely-dead collect_handle_children_with_context
- *(password)* stop labeling the weak-crypto gate test as qpdf parity
- *(job)* derive JSON completion destination
- *(json)* remove staged job compatibility re-exports
- reuse page label prefix lookup
- *(object-handle)* share ObjectValue state directly
- *(xref)* cover shared bootstrap cache branches
- *(linearization)* update /T warning test for parser-owned offset check
- *(linearization)* ignore llvm cleanup artifact
- *(linearization)* cover hint edge cases
- *(linearization)* cover malformed hint metadata
- *(linearization)* cover hint warning paths
- *(linearization)* validate decoded hint tables
- Merge pull request #1042 from fulgur-rs/feature/flpdf-whcr-malformed-xobject-skip
- Merge pull request #1043 from fulgur-rs/feature/flpdf-4g14-2-first-xref-item-offset
- Merge pull request #1034 from fulgur-rs/feature/flpdf-25kg-11-remove-missing
- Merge pull request #1041 from fulgur-rs/feature/flpdf-uxa9-outline-json-warning-order
- Merge pull request #1038 from fulgur-rs/feature/flpdf-4g14-1-linearization-check-warnings
- Merge pull request #1031 from fulgur-rs/feature/flpdf-egzr-3-2-6-31-page-label-handles
- Merge pull request #1033 from fulgur-rs/feature/flpdf-25kg-10-object-state-values
- Merge pull request #1030 from fulgur-rs/feature/flpdf-hsno-promotion-map
- *(object-handle)* delegate type reporting to values
- *(streams)* keep public pipe docs link-safe
- Merge pull request #1022 from fulgur-rs/feature/flpdf-25kg-8-type-result
- *(object-handle)* drop internal-progress wording from type_code doc
- remove redundant handle dereferences
- make object type inspection fallible
- *(check)* remove non-qpdf public check API
- Merge pull request #1018 from fulgur-rs/feature/flpdf-glm2-endstream
- Merge pull request #1012 from fulgur-rs/feature/flpdf-acgw-decrypt-prepend
- assert tolerance property, not exact byte count, for lenient AES unpad
- skip AES CBC crypt-filter oracle tests when qpdf is unavailable
- record the AES CBC cutover in the correspondence table
- make the new crypt assertions fully executable
- attribute fallback warning coverage
- attribute crypt warning coverage directly
- cover crypt fallback boundaries
- cover explicit crypt fallback diagnostics
- Merge pull request #1010 from fulgur-rs/worktree-job-module-moves
- *(job)* relocate overlay, page_collate, acroform_field_prune, attachment_list, and rotate_spec under job/
- Merge pull request #1007 from fulgur-rs/feature/flpdf-r71b-generate-reachability
- Merge pull request #1005 from fulgur-rs/feature/flpdf-3yn9-24-cli-preserve-unreferenced
- root PdfWriter lifecycle in writer module
- migrate check and filespec consumers to handles
- Merge pull request #999 from fulgur-rs/feature/flpdf-3yn9-15-6-json-followups
- *(json)* record qpdf input substitutions
- *(acroform)* cover non-page widget refs
- *(job)* move page merge into job ownership
- Merge pull request #991 from fulgur-rs/feature/flpdf-25kg-3-40-1-object-warning
- register qpdf time correspondence
- design qpdf local PDF dates
- align path helper open error expectation
- Merge pull request #987 from fulgur-rs/worktree-qpdf-deviation-audit
- *(qpdf-deviation)* mark 26 previously-unmarked no-qpdf-counterpart deviations
- *(job)* cover qpdf document check failure routes
- Merge pull request #982 from fulgur-rs/feature/flpdf-egzr-3-2-6-29-page-merge
- keep carrier replacement coverage on one line
- refactor page merge consumers onto ObjectHandle
- *(pages)* share inherited attribute walk
- Merge pull request #977 from fulgur-rs/feature/flpdf-egzr-3-2-6-22-depth-boundary
- Merge pull request #975 from fulgur-rs/feature/flpdf-u1ro-check-parity
- *(check)* require clean linearization diagnostics
- *(cli)* use qpdf-clean linearization fixture
- Merge pull request #971 from fulgur-rs/feature/flpdf-s5cw-7-copy-attachments
- Merge pull request #970 from fulgur-rs/feature/flpdf-egzr-3.2.6.28-stream-decode-trigger
- cover specialized decoded page repair
- Merge pull request #967 from fulgur-rs/feature/flpdf-egzr-3.2.6.20-cycle-null
- Merge pull request #966 from fulgur-rs/feature/flpdf-egzr-3.2.6.17-overlay-media-repair
- Merge pull request #961 from fulgur-rs/feature/flpdf-egzr-3-2-6-18-page-merge-resources
- Merge pull request #960 from fulgur-rs/feature/flpdf-egzr-3-2-6-23-resources-copy
- cover auto resource heuristic guards
- Cover page tree handle migration
- Migrate page tree rebuild to live object handles
- Merge pull request #957 from fulgur-rs/feature/flpdf-egzr-3-2-6-15-page-parent-handles
- Cover page parent handle edge paths
- Migrate page parent traversal to ObjectHandle
- Merge pull request #954 from fulgur-rs/feature/flpdf-egzr-3-2-6-12-direct-pages-root
- *(page_extract)* use canonical foreign page copy
- *(page_document_helper)* mutate pages through ObjectHandle
- *(page_form_xobject)* keep production on canonical helper
- *(page_rotate)* use canonical ObjectHandle route
- Merge pull request #948 from fulgur-rs/feature/flpdf-pages-tree-rebuild-move
- Merge pull request #947 from fulgur-rs/feature/flpdf-egzr-3-2-6-6-coalesce-dict
- Merge pull request #945 from fulgur-rs/feature/flpdf-egzr-3-2-6-5-direct-pages
- cover direct page splice defenses
- *(page_split)* cover digit_width's n=0 edge case
- *(page_split)* fold naming helpers into job::page_split, drop compat facade
- Merge pull request #943 from fulgur-rs/feature/flpdf-egzr-3-2-6-3-coalesce-fetch
- allow page-tree traversal argument set
- account for page-tree fixture guard
- account for page-tree fixture guard
- cover page-tree promotion guards
- cover page splice validation branches
- Merge pull request #940 from fulgur-rs/feature/flpdf-egzr-3-2-6-page-resources
- Merge pull request #937 from fulgur-rs/feature/flpdf-25kg-6-8-primary-encryption
- Merge pull request #939 from fulgur-rs/feature/flpdf-s5cw-2-attachment-add
- *(job)* mark the root-only branch of the permission-denied test as cov:ignore
- *(job)* cover the non-NotFound branch of qpdf_style_open_error
- *(job)* re-target rootless-catalog coverage at set_attachment_page_mode
- *(job)* make same-file guard checks portable
- *(json)* mark assert! failure-message arms cov:ignore
- *(acroform)* route overlay appearance adjustment through handles
- *(acroform)* route appearance resources through ObjectHandle
- Merge pull request #930 from fulgur-rs/feature/flpdf-q2fo-1-json-nonacroform
- fix stale qpdf correspondence after json_sections move
- *(json)* cover migrated job section branches
- *(json)* move qpdf job sections into job layer
- Merge pull request #928 from fulgur-rs/feature/flpdf-37z3-progress-recovery
- Merge pull request #927 from fulgur-rs/feature/flpdf-xm72-repair-default
- *(job)* correct QPDFJob::new's qpdf citation
- *(writer)* cover the stream-recovery ordering fix with a regression test
- *(writer)* cover linearized progress decrement
- *(writer)* cover qpdf progress contract
- cover non-array annotation copy
- cover live annotation helper routes
- Merge pull request #917 from fulgur-rs/feature/flpdf-tgcm-outline-live-recompute
- Merge pull request #915 from fulgur-rs/feature/flpdf-3yn9-16-json-cli
- close patch-coverage gaps left by the overflow/description fixes
- close JSONReactor patch coverage
- cover page and stream shape failures
- cover JSONReactor error paths
- [**breaking**] remove --show-fonts CLI flag and fonts.rs (no qpdf equivalent)
- classify qpdf JSON input tests
- exclude unreachable JSON key guard
- cover qpdf JSON value boundary
- Fix AcroForm typed inheritance fallback
- *(object-handle)* assert non-dictionary has-key warning
- *(flatten)* cover production resource merge errors
- Merge pull request #898 from fulgur-rs/feature/flpdf-5j3c-6-merge-resources-precondition
- *(object-handle)* document nested unresolved-value gap in merge_resources
- *(object-handle)* document merge resource resolution precondition
- Merge pull request #897 from fulgur-rs/feature/flpdf-5j3c-3-direct-handles
- *(flatten)* make the NeedAppearances oracle probe genuinely exercise the skip path
- Merge pull request #895 from fulgur-rs/feature/flpdf-5j3c-4-merge-resources
- *(acroform)* record two qpdf-divergence rationales found in review
- *(overlay)* describe field finalization as per-placement
- *(acroform)* cover appearance marker branches
- *(acroform)* cover foreign resource branches
- *(acroform)* cover inherited default boundaries
- Merge pull request #888 from fulgur-rs/feature/flpdf-2tfv-annotation-transform
- *(acroform)* exclude llvm coverage join artifacts
- *(acroform)* cover annotation transform boundaries
- avoid private acroform API link
- Merge pull request #883 from fulgur-rs/feature/flpdf-otki-remove-object-handle-preconditions
- Merge pull request #881 from fulgur-rs/feature/flpdf-5j3c-1-4-xobject-closure
- *(annotations)* cover direct-handle flattening paths
- Merge pull request #878 from fulgur-rs/feature/flpdf-5j3c-1-1-invert-gate
- migrate acroform analysis to canonical handles
- exclude defensive multiline error edges
- cover page helper error routes
- test canonical page helper routes
- snapshot page contents for lazy Form conversion
- migrate page consumers to canonical helper
- port remaining PageObjectHelper canonical routes
- add canonical PageObjectHelper XObject traversal
- port PageObjectHelper content and resource access
- port PageObjectHelper attributes to ObjectHandle
- *(acroform)* enumerate widgets through qpdf field map
- Merge pull request #872 from fulgur-rs/rename/acroform-get-field-and-top-level
- Merge pull request #871 from fulgur-rs/rename/overlay-geometry-qpdf-names
- Merge pull request #867 from fulgur-rs/feature/flpdf-tlz8-chain-cleanup
- Merge pull request #870 from fulgur-rs/rename/outline-get-outlines-for-page
- Merge pull request #869 from fulgur-rs/rename/writer-get-compressible-objgens
- Merge pull request #868 from fulgur-rs/rename/xref-resolve-objects-in-stream
- Merge pull request #863 from fulgur-rs/feature/flpdf-tlz8-direct-object-number
- Merge pull request #866 from fulgur-rs/feature/flpdf-9ng9-remaining
- cover indirect annotation appearance dictionaries
- simplify appearance holder detection
- make flatten result coverage explicit
- exercise bridge coverage paths
- cover annotation flattening routes
- centralize annotation appearance content
- Merge pull request #865 from fulgur-rs/feature/flpdf-3yn9-17-pagelabels-oracle
- *(reader)* note that the ASCII85 crypt-prefix expectation is not the target state
- *(reader)* pin the non-head /Crypt ASCII85 boundary against qpdf
- clarify post-cutover ASCII85 status
- format changed decoder-route file
- keep ASCII85 fixtures independent of production encoder
- *(filters)* remove legacy ASCII85 encoder route
- *(pipeline)* name the ASCII85 decoder after qpdf
- *(filters)* pin unsupported ASCII85 encode boundary
- Merge pull request #862 from fulgur-rs/feature/flpdf-tlz8-oracle
- *(reader)* fail closed on qpdf probe errors
- *(reader)* keep parity red checks explicit
- *(reader)* pin qpdf direct object-stream behavior
- migrate reader/xref consumers to ObjectHandle ([#859](https://github.com/fulgur-rs/flpdf/pull/859))
- *(annotation)* rewrite AnnotationObjectHelper on ObjectHandle, generalize field linkage ([#856](https://github.com/fulgur-rs/flpdf/pull/856))
- *(xref)* read bootstrap filter metadata through handles ([#850](https://github.com/fulgur-rs/flpdf/pull/850))
- *(writer)* migrate Catalog extension updates to ObjectHandle ([#847](https://github.com/fulgur-rs/flpdf/pull/847))
- *(writer)* keep plain trailer and ObjStm emission on ObjectHandle ([#846](https://github.com/fulgur-rs/flpdf/pull/846))
- canonicalize linearization hint encryption and cleanup ([#844](https://github.com/fulgur-rs/flpdf/pull/844))
- route linearization ObjStm and xref through ObjectHandle ([#843](https://github.com/fulgur-rs/flpdf/pull/843))
- move linearization body streams to ObjectHandle ([#842](https://github.com/fulgur-rs/flpdf/pull/842))
- *(linearization)* cut consumers over to ObjectHandle ([#841](https://github.com/fulgur-rs/flpdf/pull/841))
- [flpdf-3yn9.4] Port linearization producer through ObjectHandle ([#840](https://github.com/fulgur-rs/flpdf/pull/840))
- fuzz xref and trailer loading
- Merge pull request #837 from fulgur-rs/feature/flpdf-icv7-attachment-warnings
- Merge pull request #833 from fulgur-rs/feature/flpdf-egzr-3-2-17-handle-writeback
- Merge pull request #831 from fulgur-rs/feature/flpdf-egzr-3-2-5-4-writer-consumers
- *(writer)* cover handle-native serializer routes
- Merge pull request #828 from fulgur-rs/feature/flpdf-3yn9-20-empty-flate-fixture
- *(xref)* cover the sink=None branch of parse_xref_table's error paths
- Merge pull request #824 from fulgur-rs/feature/flpdf-25kg-3-16-7-1-array-ownership
- Merge pull request #822 from fulgur-rs/feature/flpdf-h1q6-xref-diagnostic
- Merge pull request #821 from fulgur-rs/feature/flpdf-egzr-3-2-5-2-body
- Merge pull request #815 from fulgur-rs/feature/flpdf-25kg-3-37-json-deref
- cover JSON v1 dictionary key encoding
- close canonical JSON coverage gaps
- cover canonical object JSON writer branches
- fix private JSON writer link
- map qpdf content primitive correspondence ([#811](https://github.com/fulgur-rs/flpdf/pull/811))
- Merge pull request #810 from fulgur-rs/feature/flpdf-3yn9-13-content-parser-entrypoints
- Merge pull request #807 from fulgur-rs/flpdf-9hc.43-objstm-fix-qdf
- *(qdf_fix)* cover xref-keyword-at-true-EOF boundary
- *(qdf_fix)* close patch-coverage gaps on the oracle-parity fix
- use cov:ignore-start/end so the marker lands on the reported line
- mark the unreachable Free-entry match arm cov:ignore
- simplify per /simplify review (reuse, dedup, minor efficiency)
- cover objstm marker/extends edge cases and classic-form rejection
- confine xref tombstones to registration
- correct reconstruction removal oracle
- establish tombstone lifetime oracle
- *(pages)* cover wide direct page trees
- *(object-handle)* require canonical identity keys
- Merge pull request #796 from fulgur-rs/feature/flpdf-2mkd-outline-handles
- *(outline)* bundle sibling seen-state to keep the chase call on one line
- Merge remote-tracking branch 'origin/main' into feature/flpdf-2mkd-outline-handles
- Migrate outline items to ObjectHandle
- Merge pull request #789 from fulgur-rs/feature/flpdf-25kg-3-16-1-reserved
- *(object-handle)* tighten stale reserved-rejection comment wording
- *(object-handle)* document ot_reserved reachability and unparse_resolved fallback
- *(object-handle)* exercise reserved map callback
- *(object-handle)* cover reserved writer guards
- *(object-handle)* cover copy stream destination guard
- *(reader)* cover stream copy contract guards
- *(form-field)* keep coverage on checkbox dispatch
- *(form-field)* cover malformed appearance fallback
- *(form-field)* cover canonical mutation branches
- *(form-field)* use canonical object handles
- *(embedded-files)* avoid duplicate root probing
- *(embedded-files)* cover malformed helper initialization
- *(nntree)* cover handle-native iteration and removal
- *(filespec)* cover embedded stream failure paths
- *(object-handle)* cover provider adapter contracts
- *(writer)* cover deterministic ID assertion
- *(reader)* satisfy strict xref lint
- *(reader)* move legacy stream memo payloads
- *(object-handle)* avoid scalar snapshot clones
- *(resolver)* exclude non-executable match terminator
- *(object-handle)* cover decoded stream failure
- *(reader)* mark exhaustive length cases for coverage
- *(reader)* isolate deep resolver teardown
- *(reader)* describe stream warning offsets
- *(reader)* accept attributed parser diagnostics
- *(reader)* update attributed warning expectations
- preserve qpdf stream warning attribution
- *(page-combine)* cover parse error attribution
- *(reader)* cover deep memo error paths
- *(reader)* cover materialized memo error paths
- *(pdf)* qualify replacement memo link
- *(reader)* cover parsed xref handle guards
- *(reader)* cover stale memo enumeration guard
- cover indirect page-tree kids holders
- keep coverage marker on ignored branch
- document unreachable null parent coverage branch
- *(nntree)* remove unreachable coverage branch
- *(nntree)* update preflight error expectation
- cover live canonical deletion filtering
- cover redirected tree boundary limits
- keep canonical key regression covered
- account for number-tree warning coverage markers
- account for number-tree warning coverage marker
- cover page label tree edge paths
- Port page label helper onto canonical handles
- Merge pull request #726 from fulgur-rs/feature/flpdf-3yn9-19-dr-hidden-collision
- cover overlay resource resolution errors
- scope overlay DR collision assertions
- record overlay DR hidden collision divergence
- Merge pull request #721 from fulgur-rs/feature/flpdf-25kg-3-5-1-stream-recovery
- cover canonical stream recovery branches
- Merge pull request #715 from fulgur-rs/feature/flpdf-25kg-4-2-1-dct-streaming
- fix fixture paths for CI checkout
- account for pclm coverage mapping
- finish writer patch coverage
- close writer patch coverage gaps
- update linearization writer links
- declare writer qpdf correspondence
- complete qpdf full-rewrite writer cutover
- migrate integration tests to qpdf writer
- migrate more tests to qpdf writer
- migrate linearized and page integration tests
- migrate writer integration tests to qpdf route
- make split-pages use QPDFWriter
- simplify live xref result assembly
- cover qpdf writer result xref details
- restore legacy plain writer filter contract
- align cleartext metadata assertion with qpdf
- cover qpdf-checked contents holder shapes
- cover qpdf writer metadata and QDF contracts
- resolve rewritten metadata reference
- require one qpdf writer pipeline write
- cover qpdf writer output sinks
- require exact qpdf oracle version
- cover qpdf writer lifecycle and prev gates
- clarify qpdf writer retry semantics
- add qpdf writer contract red gates
- gate qpdf parity on the expected oracle version
- *(json)* cover stream decode fallbacks
- inject deterministic V5 writer randomness
- *(xref)* harden indirect stream length coverage
- Merge pull request #706 from fulgur-rs/fix/flpdf-p1t9-bootstrap-objstm
- Merge pull request #702 from fulgur-rs/fix/flpdf-25kg.3.34.2-resolved-size
- cover reconstructed xref size diagnostics
- cover reconstruction xref cache contexts
- share xref bootstrap cache overlays
- Merge pull request #701 from fulgur-rs/codex/ci-suite-runtime
- close CI suite review gaps
- correct linearization framing test references
- *(linearization)* cover both encrypted framing outcomes end to end
- *(linearization)* remove redundant random stress loop
- cover xref diagnostic propagation paths
- Merge pull request #693 from fulgur-rs/fix/flpdf-4zt3-drop-objstm-recovery
- Merge pull request #691 from fulgur-rs/feature/flpdf-26l3-linearized-hint-splice
- *(linearization)* close patch coverage gaps
- *(linearization)* cover malformed page plan
- Merge pull request #690 from fulgur-rs/fix/flpdf-2unc-hint-stream-convergence-predicate
- Merge pull request #689 from fulgur-rs/feature/flpdf-25kg.3.30-effective-xref
- Merge pull request #688 from fulgur-rs/feature/flpdf-25kg.3.33
- Merge pull request #687 from fulgur-rs/feat/flpdf-25kg.3.32
- *(cache)* cover recovered enumeration states
- *(reader)* cover public recovery bridge branches
- add coverage tests and cov:ignore annotations for xref reconstruction
- initialize PdfOpenOptions using struct literal in tests
- format resolver tests with cargo fmt
- Merge pull request #683 from fulgur-rs/feature/flpdf-9hc.17.1-ignore-xref-streams
- *(plans)* fix five more plan/comment inaccuracies caught by review
- *(object)* serialize the default-logger captures and pin the silent getKey
- *(object)* defer the getKey and getKeys warning arms
- *(object)* cover the sinkless-resolver, dropped-document, and live-resolver routes
- *(linearization)* classify pass1 coverage exclusions
- *(linearization)* document pass1 marker invariant
- *(reader)* format warning regression
- *(reader)* update warning formatter test
- cover logger reset and identity contracts
- *(stream-filter)* cover the test doubles' decode_pipeline bodies
- state observability and finish labelling the deviation records
- name the byte gate and correct the decode-pipeline deviation records
- record the decode-pipeline ownership and factory substitutions
- *(stream-filter)* cover decode_pipeline construction, streaming, and faults
- *(pipeline)* let Flate and LZW take a borrowed or owned next
- *(reader)* record why the chased terminal is never NotYetResolved
- Merge pull request #676 from fulgur-rs/fix/flpdf-um4z-source-objstm
- *(writer)* cover ObjStm planning error paths
- *(writer)* place Preserve ObjStm by source identity
- *(writer)* renumber source-backed ObjStm groups
- *(writer)* retain Preserve ObjStm group identity
- Merge pull request #668 from fulgur-rs/feature/flpdf-qynx.8-pl-discard
- *(filespec)* use canonical Discard terminal
- restore factory correspondence accuracy
- record Pdf engine factory ownership
- *(engine)* extract Pdf factory orchestration
- Merge pull request #664 from fulgur-rs/feature/flpdf-25kg.3.26-uniform-object
- *(object_handle)* cover disconnect terminal states
- *(object_handle)* close uniform identity branch coverage
- *(object_handle)* satisfy clippy for stream identity assertion
- *(object_handle)* correct qpdf teardown scope
- *(object_handle)* map uniform slots to qpdf 11.9.0
- *(object_handle)* derive containment roots from shared slots
- Merge pull request #657 from fulgur-rs/feature/flpdf-25kg.3.19-empty-pdf-factory
- *(engine)* move Pdf::empty() out of reader.rs into new engine.rs
- port lazy original stream source
- complete string decryption coverage
- cover parser string decryption parity
- Merge pull request #651 from fulgur-rs/feature/flpdf-25kg.3.18-qpdf-parser-live
- *(parser)* scope qpdf small-stack coverage
- *(parser)* cover explicit parse recovery errors
- *(parser)* cover live recovery boundaries
- Merge pull request #649 from fulgur-rs/feature/flpdf-25kg.3.15-interpret-cf
- Merge pull request #646 from fulgur-rs/feature/flpdf-txag-linearize-encrypt
- *(linearization)* stop overclaiming the hint-stream IV-pinning fix
- *(linearization)* mark remaining defensive/coverage-artifact lines
- *(writer)* extract cipher_needs_aes_iv to fix a coverage-region split
- *(linearization)* fix stale test comment claiming linearize+encrypt is unsupported
- *(linearization)* cover resolve_catalog_adbe_status's non-Dict/Ref arm
- *(writer)* update stale single-caller comments on the ADBE helpers
- *(linearization)* note the V5 negative plaintext-leak checks' premise
- *(linearization)* cover V5R6Aes256/V5R5Aes256 and hint/xref encryption qualitative checks
- *(linearization)* guard cleartext-metadata against the default re-filter policy
- *(linearization)* fix stale qpdf citation, warn future implementers about shared xref-stream fns
- *(linearization)* cov:ignore the encrypt-emission test's failure-only lines
- *(linearization)* document write_linearized's new copy-encryption error arm
- *(linearization)* harden the id0-placeholder invariant with a debug_assert
- *(linearization)* rename cleartext-metadata test to match what it proves
- *(linearization)* cover the new encrypt-context block, mark ignored test's body cov:ignore
- *(linearization)* make the guard-message assertion branch-independent
- *(linearization)* compute /ID before renumbering
- *(linearization)* clarify ObjStm+encrypt guard is not a qpdf constraint
- *(writer)* widen encryption context visibility to pub(crate)
- *(json)* name the QPDF_json.cc module document_json (flpdf-ridh)
- *(json)* retire the materialized qpdf-key twin (flpdf-ridh)
- *(json)* split QPDF::writeJSON out of json_inspect (flpdf-ridh)
- *(qpdf-correspondence)* record ObjectHandle writer-emission primitives
- *(object_handle)* close DecodeParms non-refiltered coverage gap on 878c878c
- *(object_handle)* address review finding on faa40220
- *(object_handle)* promote try_dereference/try_is_null out of dead-code
- *(object)* promote real_literal_is_safe to pub(crate)
- Merge pull request #643 from fulgur-rs/feature/flpdf-25kg.3.13-encryption-parameters-parity
- *(reader)* point EncryptionMode at the methods that resolve a cipher
- *(reader)* pin the missing-/V rejection on both authentication paths
- *(reader)* cover the unknown crypt-filter report and the /EFF selector
- Merge pull request #640 from fulgur-rs/feature/flpdf-25kg.3.10-pipe-stream-data
- *(resolver)* share one finish counter across the pipe tests
- *(resolver)* escape the placeholder in the decoding-failure message
- *(resolver)* drop the fault reader's unreachable healthy read path
- Merge pull request #639 from fulgur-rs/feature/flpdf-bv2r-u-padding
- Merge pull request #637 from fulgur-rs/feature/flpdf-25kg.3.11-resolver-encp
- *(pipeline)* close the last two uncovered AES lines
- *(pipeline)* cover the AES stage's non-PKCS#7 strip and short-block recovery
- *(pipeline)* mark the AES stage not-yet-wired, matching the other Pl_* stages
- sweep comments that still name the old stream fields
- *(object_handle)* name the stream fields after qpdf's members
- *(object_handle)* state why sharing the payload is sound
- *(object_handle)* drop the shape-correspondence claim for Rc<Vec<u8>>
- *(object_handle)* assert buffer identity against the test's own Rc
- Merge pull request #632 from fulgur-rs/feature/flpdf-1c7z-sha2-pipeline
- Merge pull request #630 from fulgur-rs/feature/flpdf-25kg.3.5-canonical-resolver
- *(resolver)* pin that a buffer-boundary EOF still refills
- *(resolver)* cite the throw that raises `expected n n obj`
- *(resolver)* pull the input in geometric steps, not fixed ones
- *(resolver)* tighten the QPDFParser citations
- *(page_split)* take the source by value instead of copying it
- *(resolver)* pin the `endobj` half of the EOF token, and the two seeks
- *(resolver)* assert the overflow refusal without an uncovered arm
- *(resolver)* pin /AP /N nested dereference through the owning document
- *(resolver)* replace two reasoned claims in the new fixture with measured ones
- *(resolver)* pin the /Length seam with a self-referential fixture
- *(object-handle)* assert the null variants with matches!, not a mapping
- *(resolver)* evict the legacy read helpers from ResolverCore
- *(resolver)* pin that two nested read_stream frames keep separate offsets
- *(resolver)* cover the streaming read's error and EOF branches
- *(resolver)* move the canonical handle registry onto the resolver
- *(check)* drop a clone the owned snapshot made redundant, and pin why snapshots are safe
- *(resolver)* record that the loop null's two routes differ but are unobservable
- *(reader)* pin the `Arc`-not-`Rc` rationale with doctests instead of asserting it
- *(reader)* require `R: 'static`, and take `Arc<[u8]>` in `open_mem`
- *(object_handle)* correct three parity-ledger claims on the new constructor
- *(object_handle)* make the dead_code note true in both builds
- bound a /DecodeParms name to the Crypt stage that reads it
- cover inline and non-dictionary filespec name-tree values
- Merge pull request #626 from fulgur-rs/feature/flpdf-25kg.3.4-objecthandle-stream-decode
- say max_filter_chain's None is a caller's choice, not the default
- correct three claims in the replicated-snapshot ledger
- snapshot a replicated /DecodeParms once, not once per filter
- qualify the qpdf and flpdf citations added for the length accessor
- correct what a dropped document does to a /Filter handle (D1)
- size both filter arrays before snapshotting them
- state the retention-insensitivity claim for both readers
- retain only the /DecodeParms keys a filter reads
- pin the per-spec threading; narrow the non-resolving classification claim
- keep the new assertions' failure paths off the coverage gate
- pin the corpus helper's direct-only guard arm
- scope the shared-engine claim to max_output
- record the ObjectHandle-native decode boundary
- pin the warning text and zlib code the corpus leans on
- scope the D4 corpus row to reader agreement
- pin legacy and ObjectHandle decode equivalence
- pin the native decode path's Crypt provider and live indirect dictionary
- pin that the native entry point dereferences its stream dictionary
- scope the getStreamData and recovering-form parity claims
- scope the chain-count and /DecodeParms parity claims to what holds
- scope the key-order note and record the shared-fixture contract
- cite the qpdf base-class default behind set_decode_params
- pin that a non-dictionary /DecodeParms reduces to Present, not Absent
- scope the Crypt arm pinning claim to the mutations proved
- state the D2 test's pinning claim as the mutation actually proved it
- bound the ParamValue integer invariant to what each reader can honor
- split the getIntValueAsInt clamp from its Object reader
- pass DecodeParams to the Crypt stage provider
- pin what a non-dictionary /DecodeParms actually leaves in place
- take DecodeParams in StreamFilter::set_decode_params
- correct DecodeParams qpdf attributions and tighten the bridge
- give FilterSpec a shape-neutral DecodeParams
- Port qpdf page insertion ownership ([#621](https://github.com/fulgur-rs/flpdf/pull/621))
- 対応表を Phase 2 着手時に再測し、責務の帰属誤りを訂正 (flpdf-1e5g) ([#615](https://github.com/fulgur-rs/flpdf/pull/615))
- pin the exact MAX_PARSE_DEPTH boundary for trailer_key_handle ([#611](https://github.com/fulgur-rs/flpdf/pull/611))
- remove driver::Handle, consume ObjectHandle directly ([#610](https://github.com/fulgur-rs/flpdf/pull/610))
- Merge pull request #603 from fulgur-rs/feat/flpdf-egzr-3-2-1-objecthandle-api
- Fix stack-overflow abort in native ObjectHandle parser recursion
- *(flpdf)* fix accessor docs to say only unresolved indirect handles miss
- Fix resolve()/resolve_borrowed() regression on deeply nested compressed objects
- *(flpdf)* cover the remaining ObjectHandle Debug resolution states
- *(flpdf)* cover the direct-handle arm of ObjectHandle::strong_count
- *(reader)* cover delete_object's split-out object-0 early return
- *(object_handle)* close patch-coverage gaps in the materialization bridge
- *(reader)* record the narrow bounded-window-only native reparse gap
- *(reader)* mark lift's now-unreachable Stream/Operator/InlineImage/Reference arm
- *(parser)* close patch-coverage gaps in the new ObjectHandle native path
- *(reader)* cite qpdf's per-document object cache for get_object_handle identity
- *(object_handle)* fix is_null/dictionary/real_literal doc accuracy
- Merge pull request #597 from fulgur-rs/flpdf-egzr.4
- Fix rustdoc private-intra-doc-link on prepare_for_optimization
- Address remaining flpdf-test-tokenizer review findings
- Move token_type_name back out of flpdf, matching qpdf's own layout
- Simplify tokenizer_runner.rs and dedup token_type_name
- Fix rustdoc private_intra_doc_links on resolve_ref_chain
- Follow the full /Type reference chain when classifying object streams
- Fix endstream search to match qpdf's Finder algorithm, narrow qtest-driver exposure
- Remove qtest_tokenizer.rs; make tokenizer module directly pub under feature gate
- Move token_type_name to tokenizer_runner, matching qpdf test_tokenizer.cc placement
- Add flpdf-test-tokenizer binary: qtest helper for tokenizer observable parity
- classify qtest string correspondence
- *(filters)* cover leading identity Crypt stage
- *(qtest)* eliminate final patch coverage gaps
- *(qtest)* cover final parity boundaries
- *(xref)* simplify strict header parse
- *(coverage)* exercise adapter and writer boundaries
- *(qtest)* cover strict replay boundaries
- *(qtest)* cover predictor warning replay
- *(qtest)* simplify bounded fixture assertion
- *(qtest)* cover bounded recovery cleanup
- *(qtest)* cover recovery boundary mapping
- *(qtest)* cover chained recovery cleanup
- *(qtest)* cover prior recovery error data
- *(qtest)* cover final recovery warning order
- *(json)* cover portable side-file error assertion
- *(json)* make side-file open error portable
- *(pipeline)* record JSON stdio correspondence
- *(pipeline)* assert stdio callback lifecycle
- *(pipeline)* cover qpdf stdio lifecycle oracle
- *(json)* use qpdf top-level file lifecycle
- *(json)* expose side-file lifecycle for tests
- *(json)* cut side files over to PlStdioFile
- *(json)* keep batching assertion covered
- *(json)* cover raw non-finite scalar rejection
- *(json)* close chunk trace coverage gaps
- *(pipeline)* restore coverage assertions
- *(pipeline)* annotate unreachable coverage regions
- *(pipeline)* close JSON stage coverage gaps
- *(pipeline)* record JSON stage correspondence
- *(cli)* delegate JSON terminals to library
- *(json)* pin reader errors to parse category
- *(json)* remove obsolete Write surfaces
- *(json)* cut serialization over to Pipeline
- *(pipeline)* add qpdf JSON stage oracle
- *(pipeline)* verify empty concatenate writes
- Merge pull request #586 from fulgur-rs/fix/flpdf-eata-probe-etxtbsy
- *(probe)* run stand-in probe scripts through /bin/sh
- *(pipeline)* drive the LZW/PNG fake probe through a shell script
- *(pipeline)* replay every LZW/PNG oracle case against flpdf itself
- *(filters)* drop the unreachable legacy decode route
- *(filters)* correct the decode and encode contracts after the cutover
- *(filters)* route LZW and PNG predictor through the qpdf stream filter
- clarify check codec limits
- use portable true probe path
- keep codec parity assertions covered
- avoid direct exec for fake codec probes
- execute RunLength boundary fallbacks
- verify stream codecs against qpdf
- remove whole-buffer stream codecs
- cover ASCII85 pipeline edge paths
- Merge pull request #578 from fulgur-rs/feature/flpdf-qynx-3-resource-cutover
- *(resources)* exclude sink boilerplate from coverage
- clarify resource pipeline ownership
- *(content)* make resource finder failure probe portable
- *(content)* cover resource finder oracle boundary
- *(content)* remove obsolete scanner helpers
- *(resources)* use shared resource finder
- *(overlay)* cut appearance streams over to resource replacer
- *(overlay)* cut default appearance over to resource replacer
- *(content)* cut normalizer over to tokenizer pipeline
- cover qpdf token filter pipeline
- scope stream warning helper to tests
- borrow first stream filter input
- cover inline content warning location
- retain flate warnings before later decode errors
- cover stream filter driver branches
- align empty object streams with PlFlate
- cut filters over to PlFlate
- cover tokenizer probe wrapper
- *(rc4)* cover pipeline contract boundaries
- *(rc4)* stabilize probe process boundary
- *(rc4)* cut stream consumers over to PlRc4
- *(rc4)* add qpdf PlRc4 differential
- cover optimization error paths
- index optimization correspondence
- cut linearization over to optimization maps
- align xref coverage exclusions
- finish xref entry cutover
- cut over all xref entry consumers
- Merge pull request #572 from fulgur-rs/feature/flpdf-qynx-2-1-rc4-core
- pin qpdf flate finish error category
- scope stack budget regression to linux x86_64
- close pipeline review gaps
- cover pipeline boundary contracts
- record pipeline component correspondence
- satisfy pipeline lint gates
- route hint decoding through bit stream
- route hint encoding through pipelines
- share flate buffer status handling
- remove unreachable flate test states
- align flate framing cases with qpdf oracle
- exercise flate buffer exhaustion paths
- cover flate defensive state paths
- cover flate streaming edge states
- *(content)* address review feedback
- *(pages)* avoid private intra-doc link
- *(content)* cover oracle harness and string forms
- *(docs)* audit content normalizer mirror
- *(content)* gate qpdf normalizer parity
- *(content)* retain inline image callback coverage
- *(content)* replace object normalizer
- *(json)* [**breaking**] finalize exact output API
- *(json)* cover final stdio retry boundaries
- *(json)* align integration tests with live API
- *(json)* update side-file path ownership
- *(json)* update stream payload helper purpose
- *(json)* cover integration projection branches
- *(json)* cut CLI over to qpdf streaming
- *(json)* stream qpdf JSON document output
- *(json)* migrate inspection values
- *(json)* use keyed schema lookups
- *(json)* assert handler errors as bytes
- *(json)* cover unconfigured boolean handler
- *(json)* make handlers live shared handles
- *(json)* classify validation qpdf correspondence
- *(json)* cover live fallback replacement
- *(json)* remove unreachable schema branch
- *(json)* cover validation fallthroughs
- *(json)* cover every pattern schema member
- *(json)* cover schema recursive validation
- *(json)* correct parser streaming contract
- *(json)* cover diagnostic message debug output
- *(json)* classify parser qpdf correspondence
- *(json)* complete live writer branch coverage
- *(json)* document unreachable writer tag guards
- *(json)* classify core qpdf correspondence
- *(json)* cover qpdf real rounding
- *(json)* cover snapshot routing
- *(json)* cover scalar and container edges
- *(json)* cover shared value behavior
- *(tokenizer)* lock qpdf all-mode parity
- *(content)* remove duplicate content lexer
- *(appearance)* consume qpdf content events
- *(content)* migrate core callback consumers
- *(tokenizer)* mark inline layer as qpdf mirror
- *(tokenizer)* keep core layer correspondence partial
- *(tokenizer)* mark qpdf component mirror
- *(parser)* route pulls through qpdf tokenizer
- *(tokenizer)* mirror qpdf token values
- classify flpdf modules by qpdf correspondence
- *(nntree)* cover repair boundary branches
- *(nntree)* consolidate outline destination lookup
- *(nntree)* cover repaired holder writeback
- *(page-labels)* cover malformed insert propagation
- *(nntree)* cover helper boundary paths
- *(nntree)* avoid duplicate direct-array clone
- *(nntree)* pin NUL repair to qpdf oracle
- *(nntree)* share qpdf string encoding
- *(nntree)* cover malformed indirect limits
- *(nntree)* clarify qpdf lookup and allocation parity
- *(nntree)* record malformed-array parity
- *(nntree)* annotate coverage mapping artifacts
- *(nntree)* close patch coverage gaps
- *(nntree)* cover defensive engine paths
- *(nntree)* complete engine parity gates
- *(nntree)* add shared key and node storage
- *(matrix)* centralize qpdf affine transforms
- *(pdf-version)* centralize version constants
- *(writer)* cover malformed version encryption floor
- route PDF versions through PdfVersion
- cover qpdf name escape recovery
- cover qpdf tokenizer edge states
- route lexical readers through tokenizer
- align real fixture with qpdf number tokens
- add qpdf-shaped object tokenizer
- *(writer)* preserve xref stream path coverage
- *(writer)* drop duplicated plain xref cases
- *(writer)* route generate through plain pipeline
- *(writer)* make preserve fallback assertion exhaustive
- *(writer)* align preserve assertions with plain plan
- *(writer)* pin preserve ObjStm source-number order
- *(writer)* route preserve through plain pipeline
- *(writer)* make disable placement assertion exhaustive
- *(writer)* cover plain body error propagation
- *(writer)* route disable through plain pipeline
- *(writer)* document planner coverage invariants
- *(writer)* cover plain plan invariants
- *(writer)* add logical plain write plan
- *(writer)* cover plain xref edge cases
- *(writer)* assemble xref from body layout
- *(writer)* exclude unreachable ObjStm wrap error arm
- *(writer)* extract physical serializers
- cover xref diagnostics through fallback
- Merge branch 'stack/flpdf-15jp-normal-object-routing' into stack/flpdf-15jp-container-xref-routing
- Merge branch 'stack/flpdf-15jp-stream-completion' into stack/flpdf-15jp-normal-object-routing
- require real endstream when requested
- require a stream recovery terminator
- Merge branch 'stack/flpdf-15jp-file-object-syntax' into stack/flpdf-15jp-stream-completion
- gate stacked layers with complete coverage
- add qpdf file-object syntax model

## [0.4.0](https://github.com/fulgur-rs/flpdf/compare/v0.3.0...v0.4.0) - 2026-07-24

### Fixed

- *(linearize)* drop stale live generations
- *(writer)* remap removed refs in generate trailer
- *(writer)* avoid cloning stream payloads in ObjStm walk
- *(writer)* address preserve review findings
- *(writer)* resolve qpdf signature key visibility
- *(writer)* isolate qpdf preserve eligibility
- *(writer)* constrain qpdf preserve object streams
- *(writer)* port qpdf null-aware standard enqueue
- *(linearize)* retain exact page users for objstm routing
- *(linearize)* address final object user review
- *(linearize)* preserve qpdf thumbnail user order
- preserve first-page ObjStm container order
- *(linearize)* match qpdf preserved ObjStm union routing
- match qpdf file object parsing

### Other

- Merge commit '95f37c93' into refactor/flpdf-9hc-41-linearize-null-walk
- Merge commit '9d1e73f9' into refactor/flpdf-9hc-41-linearize-null-walk
- *(linearize)* complete merged xref fixture
- Merge updated null traversal base into generate layer
- *(writer)* cover empty preserve ID path
- *(qpdf-null)* cover dictionary visibility helpers
- *(writer)* share qpdf null resolution
- *(linearize)* reuse object-user routing snapshot
- *(linearize)* fix routing snapshot documentation
- *(linearize)* retain object-user routing snapshot
- Merge pull request #521 from fulgur-rs/fix/flpdf-19ac-firstpage-objstm-order
- *(linearize)* cover thumbnail user routing
- *(linearize)* avoid private rustdoc link
- *(linearize)* annotate unreachable route invariant
- *(linearize)* cover qpdf container placement invariants
- *(linearize)* retain qpdf ObjStm container routes
- Match qpdf QDF ignore_newline semantics
- *(flpdf-10de)* pin indirect QDF contents array parity

## [0.3.0](https://github.com/fulgur-rs/flpdf/compare/v0.2.1...v0.3.0) - 2026-07-22

### Added

- *(flpdf-7nu4)* index outlines by destination page
- *(flpdf-x5yi)* support direct outline values
- *(flpdf-nm2o)* match qpdf outline destinations
- *(flpdf-nm2o)* add qpdf PDF string decoder
- *(flpdf-9hc.14.7)* deep outline walker with cycle detection and /Prev/Next diagnostic
- *(flpdf-9hc.14.8)* merge /PageLabels across all merge_documents inputs
- *(flpdf-9hc.14.8)* reconstruct /PageLabels in extract_pages
- *(flpdf-9hc.14.8)* reconstruct /PageLabels per --split-pages chunk
- *(flpdf-9hc.14.5)* outline /A action coverage (GoTo/GoToR/URI/Launch/Named)
- *(flpdf-9hc.14.6)* outline /SE structure-element link preservation and pruning
- *(flpdf-9hc.14.4)* /PageLabels number tree writer with rebalance
- *(flpdf-9hc.14.2)* read/write /Names /Dests name tree
- *(flpdf-9hc.14.1)* read/write catalog /Dests with page remap

### Fixed

- *(flpdf-9hc.38.2.1)* preserve qpdf repair state
- *(flpdf-9hc.38)* preserve qpdf repair state
- *(flpdf-9hc.38)* preserve incremental trailer refs
- *(flpdf-9hc.38)* discover trailer dangling refs
- *(flpdf-9hc.38)* include dangling refs in json metadata
- *(flpdf-9hc.38)* match dynamic qpdf json metadata
- *(flpdf-9hc.38)* build selected json sections lazily
- *(flpdf-9hc.38)* preserve json repair warnings
- *(flpdf-9hc.38)* match qpdf short name tree handling
- *(flpdf-9hc.38)* match qpdf name tree begin preflight
- *(flpdf-9hc.38)* match qpdf name tree search order
- *(flpdf-9hc.38)* complete malformed name tree repair
- *(flpdf-9hc.38)* repair malformed outline name trees
- *(flpdf-9hc.38)* close final outline parity gaps
- *(flpdf-9hc.38.2)* match qpdf outline JSON v2
- *(flpdf-7nu4.1)* normalize zero outline page bucket
- *(flpdf-guru)* match qpdf outline scalar accessors
- *(flpdf-3g9k)* remove unreachable depth guard
- *(flpdf-3g9k)* match qpdf outline depth boundary
- *(flpdf-x5yi)* stop outlines at resolved null
- *(flpdf-0hrl)* preserve document carrier boundaries
- *(flpdf-0hrl)* mirror qpdf page-boundary null-out in merges
- *(flpdf-0hrl)* null copied removed pages during extraction
- *(flpdf-nm2o)* preserve malformed qpdf destination keys
- *(flpdf-9hc.14.8)* qualify Self::labels_for_page_range in LabelRange doc
- *(flpdf-9hc.14.8)* page-label reconstruction bugs + qpdf-shaped write API
- *(flpdf-9hc.14.5)* resolve indirect /S in resolve_node_dest fallback
- *(flpdf-9hc.14.5)* borrow action in resolve_node_dest; non-destructive test helper
- *(flpdf-9hc.14.4)* use checked arithmetic + i64::try_from at usize boundaries
- *(flpdf-9hc.14.4)* merge redundant neighbor after insert_pages shift too
- *(flpdf-9hc.14.2)* qualify [ObjectRef] intra-doc link with crate::
- *(flpdf-9hc.14.2)* put cov:ignore markers on the flagged lines themselves

### Other

- *(flpdf-9hc.38)* cover name tree lookup shapes
- *(flpdf-9hc.38.1)* remove outline-specific policy
- *(flpdf-0hrl)* reuse selected page sets
- *(flpdf-0hrl)* clarify inline destination remap order
- *(flpdf-0hrl)* address merge null-out review
- *(flpdf-0hrl)* add generic page-boundary closure root
- *(flpdf-nm2o)* pin qpdf outline destination oracle
- *(flpdf-nm2o)* [**breaking**] remove typed outline actions
- *(flpdf-nm2o)* cover missing destination stores
- *(flpdf-nm2o)* cover qpdf UTF-16LE decoder
- *(flpdf-9hc.14.9)* correct rebuild_page_tree preservation scope
- *(flpdf-9hc.14.9)* scope outline/dest preservation claim per operation
- *(flpdf-9hc.14.9)* tighten fixture edge cases per iter-5 findings
- *(flpdf-9hc.14.9)* tighten test-helper doc comments per iter-4 findings
- *(flpdf-9hc.14.9)* drop unnecessary clones per iter-2 findings
- *(flpdf-9hc.14.9)* partially DRY test helpers per iter-1 findings
- *(flpdf-9hc.14.9)* outline + page-label round-trip and page-op e2e suite
- *(flpdf-9hc.14.7)* remove Drop on OutlineNode; cap walk depth at 5K
- *(flpdf-9hc.14.7)* explain why n.title/n.action need clone in tests
- *(flpdf-9hc.14.7)* cover non-dict-item branches in the new iterative walkers
- *(flpdf-9hc.14.8)* cov:ignore panic guards in to_dict prefix tests
- *(flpdf-9hc.14.8)* fix empty-primary label pollution + UTF-16BE prefix
- *(flpdf-9hc.14.8)* eliminate redundant /PageLabels tree parses (4 HIGH)
- *(flpdf-9hc.14.8)* apply iteration-4 defensive-check findings
- *(flpdf-9hc.14.8)* apply iteration-3 comment findings
- *(flpdf-9hc.14.8)* apply iteration-2 comment findings
- *(flpdf-9hc.14.8)* refine iteration-1 findings
- *(flpdf-9hc.14.8)* fix private-intra-doc-link warning
- *(flpdf-9hc.14.8)* mark defensive test-shape-guard panics cov:ignore
- *(flpdf-9hc.14.5)* 7 codex round-2 fixes on /A action typing
- *(flpdf-9hc.14.5)* apply iteration-5 comment refinements
- *(flpdf-9hc.14.5)* comment intent for borrow-then-move and stack-owned resolve
- *(flpdf-9hc.14.5)* apply roborev iteration-2 LOW findings
- *(flpdf-9hc.14.6)* read-then-write in walk_outline_se (medium)
- *(flpdf-9hc.14.6)* assert /SE round-trip target still resolves
- *(flpdf-9hc.14.6)* cover non-dictionary outline item in /SE prune walk
- *(flpdf-9hc.14.4)* insert_pages preserves surviving labels; remove_pages doc
- *(flpdf-9hc.14.4)* preserve default decimal labels in remove_pages fallback
- *(flpdf-9hc.14.4)* cover remove_pages fabricated-None and trailing-shift paths
- *(flpdf-9hc.14.4)* O(N) remove_pages + write_labels key dedup
- *(flpdf-9hc.14.4)* cover overflow branches from checked-arithmetic fix
- *(flpdf-9hc.14.2)* normalise name-tree dest page refs through holder
- *(flpdf-9hc.14.2)* cover check_name_tree_dests in-loop continue
- *(flpdf-9hc.14.2)* mirror check_legacy_dests short-circuit in check_name_tree_dests
- *(flpdf-9hc.14.2)* cover non-dict /Names fallback in name_tree_dests
- *(flpdf-9hc.14.2)* reader follows multi-hop /Names + unstable sort
- *(flpdf-9hc.14.2)* close patch-coverage gaps in the /Names /Dests writer
- *(flpdf-9hc.14.1)* resolve alias through chained /Dests dict
- *(flpdf-9hc.14.1)* document /Kids bare-ref holder chain limitation
- *(flpdf-9hc.14.1)* cover non-dict /Dests + holder-chain depth cap
- *(flpdf-9hc.14.1)* follow /Dests + page-ref holder chains
- *(flpdf-9hc.14.1)* cover in-loop continue when only some /Dests lack a page ref
- *(flpdf-9hc.14.1)* short-circuit check_legacy_dests when nothing to validate
- *(flpdf-9hc.14.1)* cover check_legacy_dests early-return branches

## [0.2.1](https://github.com/fulgur-rs/flpdf/compare/v0.2.0...v0.2.1) - 2026-07-19

### Added

- *(flpdf-4r6l.4)* port qpdf ResourceReplacer / adjustAppearanceStream
- *(flpdf-4r6l.3)* adjustDefaultAppearances (/DA Font-name rewrite)
- *(flpdf-4r6l.2)* mergeResources conflict rename + dr_map threading

### Fixed

- *(flpdf-4r6l.4)* lazily trigger the source /DR merge on the first field-bearing annot
- *(flpdf-4r6l.4)* freeze og_to_name snapshot lazily, not eagerly, in AP-stream re-merge
- *(flpdf-4r6l.4)* fix broken intra-doc link to a private sibling function
- *(flpdf-4r6l.4)* port qpdf's two-phase AP-stream rename + drop presence guard
- *(flpdf-4r6l.4)* update stream /Length on successful re-encode
- *(flpdf-4r6l.4)* fall back to FlateDecode when AP-stream re-encode fails
- *(flpdf-4r6l.4)* make AP-stream content decode/re-encode non-fatal
- *(flpdf-4r6l.4)* port qpdf's findEI 10-token lookahead for inline images
- *(flpdf-4r6l.4)* resolve indirect category sub-dicts + implement AP double-conflict rename
- *(flpdf-4r6l.4)* treat BI/ID/EI inline image data as opaque in resource_replacer
- *(flpdf-4r6l.4)* cov:ignore the last if-let closing brace
- *(flpdf-4r6l.4)* close patch-coverage gaps in the new AP-stream port
- *(flpdf-4r6l.3)* mark closing-brace instrumentation artifact as cov:ignore
- *(flpdf-4r6l.3)* clear stale DR renames before annotation-only placements
- *(flpdf-4r6l.3)* rewrite /Properties in /DA + reuse verbatim inserts
- *(flpdf-4r6l.3)* handle indirect /DA and rewrite non-Font operators
- *(flpdf-4r6l.3)* per-placement merge + escape /DA rename bytes
- *(flpdf-4r6l.3)* clear by_name at each merge start (stale-map leak)
- *(flpdf-4r6l.3)* source-ref-keyed dr_map reuse + resolve indirect /DR/Font
- *(flpdf-4r6l.3)* dest-scoped dr_map + reuse prior rename across placements
- *(flpdf-4r6l.3)* silence coverage on malformed-/DA match arm
- *(flpdf-4r6l.2)* shallow-copy indirect dest sub-dict into fresh ref
- *(flpdf-4r6l.2)* resolve indirect /DR resource-type refs in merge_resources_shallow

### Other

- *(flpdf-4r6l.4)* cover the qpdf-verified undecodable-filter+collision case
- *(flpdf-4r6l.4)* cover EI-followed-by-delimiter branch in inline-image scan
- *(flpdf-4r6l.4)* unignore existing-/DR overlay byte gate
- *(flpdf-4r6l.3)* assert on category() presence, not is_empty()
- *(flpdf-4r6l.3)* cover /DA operand-parse-error branch, tidy fixture loop
- *(flpdf-4r6l.3)* unit tests for adjust_default_appearance
- *(flpdf-4r6l.2)* drop intermediate src_types Vec in merge_resources_shallow
- *(flpdf-4r6l.2)* unit tests for DR merge conflict rename
- *(flpdf-4r6l.1)* cov:ignore the #[ignore]d Layer 4 byte gate body
- *(flpdf-4r6l.1)* ignored byte gate for AcroForm /DR merge collision

## [0.2.0](https://github.com/fulgur-rs/flpdf/compare/v0.1.10...v0.2.0) - 2026-07-18

### Added

- *(flpdf-9hc.34)* overlay copy-annotations byte-identical parity
- *(flpdf-9hc.34)* wire annotation copy through overlay pipeline
- *(flpdf-9hc.34)* survey_source_annotations + template_from_survey
- *(flpdf)* broaden /ADBE strip trigger to any /ADBE key (qpdf L1387 parity)

### Fixed

- *(flpdf-hdsz)* route incremental xref-stream trailer /ID through compact writer
- *(flpdf-hdsz)* route xref-stream trailer /ID through compact writer + review touch-ups
- *(flpdf-hdsz)* route incremental trailer /ID through qpdf-compact writer
- *(flpdf-hdsz)* drop array token-boundary rule; hand-roll trailer /ID like qpdf
- *(flpdf)* repair broken intra-doc links in spec_page_sources
- *(flpdf)* clippy fixes for CI Quality gate
- *(flpdf-9hc.34)* roborev review 2133 findings
- *(flpdf-9hc.34)* roborev review 2132 findings
- *(flpdf-9hc.34)* roborev review 2131 findings
- *(flpdf-9hc.34)* roborev review 2130 findings
- *(flpdf-9hc.34)* roborev review 2129 findings
- *(flpdf-9hc.34)* roborev review 2128 findings
- *(flpdf)* PageRange::resolve preserves duplicates (qpdf-parity)
- *(flpdf-cli)* emit `wrote file` per split chunk, not the never-written template
- *(flpdf)* preserve explicit newline_before_endstream=Yes under QDF; narrow No's EOL check to '\n' (PR #473 review)
- *(flpdf)* reduce clones in QDF /Contents pre-scan (PR #473 review)
- *(flpdf)* emit QDF %% Page N and %% Contents for page N markers (flpdf-9hc.16.13)

### Other

- *(flpdf)* tighten CLI byte-gate forward-pointer scope
- *(flpdf)* update overlay.rs deferral comment to point at CLI byte gate
- *(flpdf-hdsz)* materialize xref-stream regression assert message for patch-coverage
- *(flpdf-hdsz)* materialize assert-message renderings for patch-coverage
- *(flpdf-9hc.34)* cov:ignore-block for fully_qualified_name_of /Parent walk
- *(flpdf-9hc.34)* cov:ignore for defensive / malformed-input / llvm-cov artifact branches
- *(flpdf-9hc.34)* fixture for source with annots but no /AcroForm + simplify merge_resources_shallow
- *(flpdf-9hc.34)* copy-annotations byte gate for dest with indirect /Fields
- *(flpdf-9hc.34)* copy-annotations byte gate for source /P + inline annot
- *(flpdf-9hc.34)* copy-annotations byte gate for source /AcroForm with direct /DR
- *(flpdf-9hc.34)* copy-annotations byte gate for dest with existing /AcroForm
- *(flpdf-9hc.34)* copy-annotations byte gate for source /AcroForm /DA + /Q defaults
- *(flpdf-9hc.34)* underlay copy-annotations byte gate
- *(flpdf-9hc.34)* cov:ignore-block reader.rs linearized_hint_ref match guard
- *(flpdf-9hc.34)* cover remaining RealLiteral gaps and cov:ignore llvm-cov artifacts
- *(flpdf-9hc.34)* unit-test Object::RealLiteral match arms
- *(flpdf-9hc.34)* overlay_annotations module skeleton
- *(flpdf-9hc.34)* fixtures/goldens + place_form_xobject returns cm
- *(flpdf)* update adbe_ext_qpdf_parity module doc — INJECTION cases are now present
- *(flpdf)* byte-gate for /ADBE inject parity vs qpdf 11.9.0 (3 shapes)
- *(flpdf)* scope module doc to REMOVAL and drop redundant stem arg in assert_parity
- *(flpdf)* rename adbe_removal_qpdf_parity → adbe_ext_qpdf_parity + parametrise helpers
- *(flpdf)* byte-gate for /ADBE removal parity vs qpdf 11.9.0
- *(flpdf)* catalog_has_extensions_adbe uses resolve_borrowed + indirect-ref test
- *(flpdf)* failing test for /ADBE strip preserving non-ADBE prefix
- *(flpdf)* failing test for /ADBE strip when source lacks /ExtensionLevel
- warn about cargo-machete / cargo-udeps false positives
- document DEFLATE backend consumer-choice policy in README
- *(flpdf)* update stale QDF newline-promotion references (flpdf-9hc.16.13)
- *(flpdf)* overlay+QDF byte-gate for two-overlay declaration order (flpdf-9hc.16.13)
- *(flpdf)* overlay+underlay+QDF byte-gate same-page composition (flpdf-9hc.16.13)
- *(flpdf)* overlay+QDF byte-gate for single-page overlay (flpdf-9hc.16.13)

## [0.1.10](https://github.com/fulgur-rs/flpdf/compare/v0.1.9...v0.1.10) - 2026-07-10

### Added

- *(flpdf)* add overlay_verbose_report inspection API
- *(flpdf-cli)* default to newline-before-endstream=never (qpdf parity)
- *(flpdf)* inject Catalog /Extensions /ADBE when effective ext > 0
- *(flpdf)* add effective_pdf_version_and_ext pairwise helper
- *(flpdf)* add WriteOptions::min_extension_level
- *(flpdf)* promote adobe_extension_level to pub Pdf method

### Fixed

- *(flpdf)* restore Catalog dirty flag + resolve preexisting clippy
- *(flpdf)* fold encryption floor into version race + snapshot Catalog
- *(flpdf)* honor ObjStm floor + force_version in pairwise ext rule
- *(flpdf)* honor pairwise ext rule + inject ADBE before generate dispatch

### Other

- *(flpdf)* pass n_source into resolve_spec_pairs to avoid double page_refs walk
- *(flpdf)* cover overlay_verbose_report error propagation
- *(flpdf)* extract kind_stable_partition helper
- *(flpdf)* split resolve_spec_pairs out of spec_page_sources
- *(flpdf)* guard write_qdf public wrapper against Never-framing regression
- *(flpdf)* cover strip_adbe_extension edge cases + mark defensive branches
- *(flpdf)* drop redundant to_owned() on eff_ver in inject call site
- *(flpdf)* mark defensive branches in inject_adbe_extension cov:ignore
- *(flpdf)* drop stale flpdf-9hc.16.8 defer note in overlay byte_gate
- *(flpdf)* library byte gate for encrypted-source overlay ext_level
- *(flpdf)* library byte gate for pure version-floor overlay

## [0.1.9](https://github.com/fulgur-rs/flpdf/compare/v0.1.8...v0.1.9) - 2026-07-07

### Fixed

- *(linearize)* classify first-page /Thumb target as lc_first_page_shared (flpdf-hn1g.16)
- *(linearize)* gate generate-mode part7 container routing on others (flpdf-pn7h)

### Other

- *(linearize)* reuse live set + drop per-thumb own_set alloc (flpdf-hn1g.16)
- *(linearize)* thumb detection via accessor chain for patch-coverage (flpdf-hn1g.16)
- *(linearize)* byte-identical generate-mode thumb-firstpage-shared vs qpdf (flpdf-hn1g.16)
- *(linearize)* thumb-target-is-first-page-object classification tests (flpdf-hn1g.16)
- *(linearize)* pin generate-mode byte golden for otherpage-shared docother drift (flpdf-w0vu)
- Merge pull request #464 from fulgur-rs/fix/pn7h-generate-others-gate

## [0.1.8](https://github.com/fulgur-rs/flpdf/compare/v0.1.7...v0.1.8) - 2026-07-04

### Fixed

- *(linearize)* repair page tree unconditionally, matching qpdf 11.9.0 getAllPagesInternal (no reconstruction gate) (flpdf-s5i2)
- *(flpdf-jggp)* /Info is number-sorted lc_other, not a fixed part9-head slot

### Other

- Merge pull request #458 from fulgur-rs/test/flpdf-d8pc-rotate-inheritance-byte
- *(linearize)* add flpdf-s5i2 implementation plan; rustfmt test reflow
- *(linearize)* qpdf-oracle byte-identical golden for reconstructed shared-page input (flpdf-s5i2)
- *(linearize)* reconstructed interior /Type override + clean-input no-op regression (flpdf-s5i2)

### Added

* flpdf-9hc.9.9: `/Rotate` flattening — `flatten_rotation_on_pages` bakes a page's
  effective `/Rotate` into its content via a prepended `cm` matrix, transforms the
  page boxes (`/MediaBox`, `/CropBox`, `/BleedBox`, `/TrimBox`, `/ArtBox`) and
  annotation `/Rect` with the same matrix, and clears `/Rotate` to `0`. Visual
  rendering is unchanged. Caveat (held for review): annotation `/QuadPoints` and
  `/AP` `/Matrix` are not rotated, and output is not byte-identical to the source.

## [0.1.7] - 2026-07-04

<!-- Release notes generated using configuration in .github/release.yml at main -->

### Features
* feat(writer): NewlineBeforeEndstream::Never + cmp-diff-0 vs qpdf [flpdf-onao] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/303
* feat(flpdf): qpdf null-out parity for --pages outline/named-dest remap (flpdf-9hc.20.32) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/313
* feat(flpdf): qpdf null-out parity for --pages link-annot & /OpenAction dests (flpdf-9hc.20.33) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/315
* feat(flpdf): qpdf drop parity for --pages struct-tree StructElem /Pg (flpdf-9hc.20.35) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/316
* feat(workflow): pre-PR patch-coverage gate (flpdf 100%, cli best-effort) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/319
* feat(flpdf): qpdf --pages MCR/OBJR /Pg drop parity (flpdf-h2sm) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/318
* feat(flpdf): qpdf --pages thread-bead /P drop parity (flpdf-9hc.20.34) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/320
* feat(cli): qpdf-format stderr diagnostics (WARNING: <file>: <msg>) (flpdf-tc3e) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/321
* feat(cli): qpdf --check stdout checking block (flpdf-l3jx) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/324
* feat(flpdf): extract_pages multi-page extract with shared-resource dedup (flpdf-5h5.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/325
* feat(fuzz): cargo-fuzz whole-document harness open→check→write (flpdf-hn1g.2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/331
* feat(flpdf): multi-document merge primitive (merge_documents) — qpdf --pages parity (flpdf-5h5.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/329
* feat(flpdf): #![forbid(unsafe_code)] on flpdf + flpdf-cli (flpdf-hn1g.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/335
* feat(flpdf): opt-in decode-output limits + /Filter chain length cap (flpdf-hn1g.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/338
* feat(flpdf): qpdf-equivalent --deterministic-id (flpdf-9hc.13.3/.13.6/.13.7) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/337
* feat(flpdf): byte-level qpdf /ID parity for --deterministic-id (flpdf-9hc.13.9) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/339
* feat(flpdf): deterministic /ID for linearized output (flpdf-9hc.13.8) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/340
* feat(flpdf): --check decodes page content streams, errors on decode failure (flpdf-gvyz) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/345
* feat(flpdf): --check opt-in decode-memory-limit (zip-bomb guard) (flpdf-svbm) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/348
* feat(flpdf): linearized output byte-identical to qpdf --linearize --deterministic-id (flpdf-9hc.13.10) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/350
* feat(flpdf): preserve already-lone-/FlateDecode streams verbatim (qpdf parity) (flpdf-9slx) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/354
* feat(flpdf): deterministic /ID direct-write — flat paths, qpdf mechanism (L1, flpdf-9hc.13.12) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/360
* feat(flpdf): deterministic /ID direct-write — classic linearized (qpdf 2-pass) (L2, flpdf-u5m8) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/361
* feat(flpdf-cli): overlay/underlay segment parser (flpdf-9hc.16.1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/362
* feat(flpdf): overlay/underlay page content patching + byte gate (flpdf-9hc.16.3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/364
* feat(flpdf): overlay/underlay page-range mapping (flpdf-9hc.16.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/365
* feat(flpdf): compose multiple overlay/underlay specs (flpdf-9hc.16.5) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/366
* feat(flpdf-cli): wire --overlay/--underlay into rewrite (flpdf-9hc.16.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/367
* feat(flpdf): floor linearized ObjStm header to 1.5 on real emission (flpdf-6pcx · stack 2/3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/372
* feat(flpdf): qpdf-faithful xref-stream encoder — predictor 12, /W [1 2 1] (flpdf-6pcx · stack 3/3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/373
* feat(flpdf): wire qpdf xref-stream encoder into linearized writer — two-pass writePad (flpdf-4z56 · stack 4/5) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/374
* feat(flpdf): ObjStm container byte-parity — qpdf offset table + dict key order (flpdf-0i0s · stack 5/5) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/375
* feat(flpdf): deterministic /ID[1] byte-parity via qpdf pass-1 digest (flpdf-9ntt · stack 6/6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/376
* feat(flpdf): ObjStm linearized qpdf structural parity (numbering/member-set/check-clean) — epic flpdf-ihb by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/371
* feat(flpdf): qpdf generate-mode ObjStm port — DFS order, even split, container-first renumber (flpdf-g6hb.1, WIP) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/381
* feat(flpdf): show-linearization (qpdf --show-linearization compat) + hint-stream decoder by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/383
* feat(flpdf-cli): qpdf-zlib-compat feature + E2E byte-identical CLI verification by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/385
* feat(flpdf): linearized generate ObjStm byte-identical at >cap (Phase 2, flpdf-g6hb.2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/382
* feat(flpdf): in_open_document linearization category (objstm-generate) (flpdf-1dmy) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/386
* feat(flpdf): in_outlines linearization category — Outlines hint table (objstm-generate part9) (flpdf-rm09) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/387
* feat(linearization): thumbnail lc categories route to part9 (flpdf-b2lp) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/395
* feat(flpdf-9hc.13.11): preserve non-16-byte /ID[0] under --deterministic-id (qpdf getOriginalID1 parity) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/417
### Bug Fixes
* fix(writer): never emit object 0 as a body object in plain rewrite [flpdf-9hc.31] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/296
* fix(extract): neutralize cross-page annotation destinations [flpdf-4924] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/299
* fix(writer): Catalog-first object renumbering for plain rewrite [flpdf-9hc.32] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/300
* fix(writer): emit stream dicts in qpdf key order (/Length pulled out) [flpdf-tqu1] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/301
* fix(writer): classic trailer on the 'trailer' line in qpdf key order [flpdf-9hc.20.28] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/302
* fix(extract): neutralize /SD and cross-page /P vectors targeting absent pages (flpdf-2tmg) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/307
* fix: resolve indirect /V and /DV in FormFieldObjectHelper::field_value by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/309
* fix: re-open qdf+Never output with indirect /Length holder (flpdf-9hc.20.31) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/310
* fix: normalize indirect stream-valued fonts to their dictionary (flpdf-k8ms) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/312
* fix(flpdf): emit qpdf-compatible warning sequence for xref repair (flpdf-ny1f) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/317
* fix(flpdf): null-out guards surviving remapped refs (flpdf-9hc.20.36) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/323
* fix(flpdf): bound parser recursion depth to prevent stack overflow (flpdf-hn1g.1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/327
* fix(flpdf): bound object-stream /Extends chain depth to prevent stack overflow (flpdf-hn1g.7) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/328
* fix(cli): gate deprecated R=5 (AES-256) write behind --allow-weak-crypto by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/330
* fix(flpdf): bound ref-walker inline structural depth across 8 walkers (flpdf-hn1g.9) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/332
* fix(flpdf): bound inherited_field_value /Parent chain depth (flpdf-hn1g.3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/334
* fix(flpdf): preserve /DR resource named /P on standalone field-copy path (flpdf-4ue7) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/333
* fix(flpdf): eradicate remaining holder-chain matching gaps via shared resolve_ref_chain (flpdf-k7xx) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/336
* fix(flpdf): drop /GoTo /SD in primary inline /OpenAction, fall back to /D (flpdf-ahkf) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/342
* fix(flpdf): follow holder chains across structural one-hop resolve sites (flpdf-3x23) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/341
* fix(flpdf): collapse ResourcesLoc::Indirect holder chain to terminal (flpdf-12jh) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/343
* fix(flpdf): name/number tree root omits /Limits (ISO 32000-2 7.9.6/7.9.7, qpdf parity) (flpdf-k42w) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/347
* fix(flpdf): repair private-item rustdoc intra-doc links (flpdf-2mn) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/351
* fix(flpdf): show-encryption[-key] weak-crypto correct-password parity with qpdf (flpdf-ysb5) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/353
* fix(flpdf): --check opens weak-crypto files as read-only inspection (flpdf-mc7f) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/355
* fix(flpdf): drop OBJR /Obj-survived annotation /P, GC orphan page (qpdf --pages parity) (flpdf-u2kh) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/356
* fix(flpdf): drop thread-bead /P to a removed page nulled by a surviving dest (flpdf-eyey) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/358
* fix(flpdf): linearized ObjStm byte-parity for ineligible first-page shared stream (flpdf-ihb.2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/380
* fix(flpdf): drop source ObjStm/XRef structural containers from linearized body (flpdf-zbf9) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/388
* fix(flpdf): route UseOutlines ObjStm outline containers to first-page section (flpdf-vvjr.1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/389
* fix(flpdf): route classic linearize outline objects to correct half (flpdf-vvjr.2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/390
* fix(in_outlines): exclude second-half ObjStm containers from Shared Object Hint Table by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/392
* fix(hint): in_open_document precedence + skip OD ObjStm containers from first-page SOHT by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/393
* fix(plan): verify multi-container OD ordering (flpdf-699x) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/394
* fix(linearization): preserve keeps source ObjStm grouping at >cap (flpdf-ihb.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/397
* fix(overlay): close 4 Form XObject byte-parity gaps vs qpdf (flpdf-9hc.16.10) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/399
* fix(linearize): drop orphaned indirect /Length holders to match qpdf GC (flpdf-2vfg) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/400
* fix(rewrite): drop orphaned indirect /Length holders on full-rewrite paths (flpdf-sqkq) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/401
* fix(cli): close overlay/underlay behavior & qpdf-parity gaps (flpdf-9hc.16.9) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/402
* fix(linearize): order in_outlines above in_open_document for shared streams (flpdf-ci0r) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/403
* fix(cli): honor explicit empty --to= / --repeat= in overlay (flpdf-9hc.16.11) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/404
* fix(writer): suppress generated object/xref streams under forced sub-1.5 header (flpdf-ipc6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/406
* fix(writer): downgrade inherited xref-stream form to classic table when force<1.5 (flpdf-w35w) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/407
* fix(linearize): exclude part9 outline-routed containers from part8 SOHT (flpdf-7aek) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/405
* fix(linearize): emit second-half ObjStm containers in part rank order (flpdf-g1eu) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/409
* fix(linearize): emit ineligible part6 outline stream after its container (flpdf-q9o3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/408
* fix(writer): directize /Length for kept-holder passthrough/non-decodable streams (flpdf-q1j2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/410
* fix(linearize): first-page closure ignores /Length holders + part6 source-number order (flpdf-hwx0) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/411
* fix(linearize): route open-document closure to part4 in preserve/disable mode (flpdf-lubb) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/412
* fix(writer): direct-ize /Length under --stream-data=preserve (flpdf-3g8o) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/414
* fix(linearize): GC unreachable source lin-artifacts when re-linearizing (flpdf-phfu) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/413
* fix(cli): plain rewrite must not prune /Resources entries (flpdf-79ef) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/415
* fix(writer): skip /Length edges in renumber walk, drop pre-GC orphan scan (flpdf-orv9) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/416
* fix(linearize): apply in_outlines>first-page precedence on classic path (flpdf-q2zw) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/418
* fix(overlay): normalize box geometry like qpdf getArrayAsRectangle (flpdf-lkk7) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/419
* fix(golden): tolerate placeholder-JPEG warning in kept-indirect-length --check (flpdf-rnai) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/420
* fix(linearize): drop unplanned refs from generate-mode ObjStm batches (flpdf-4vpi) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/421
* fix(linearize): harden canonical_shared_hints sort against missing renumber entry (flpdf-hn1g.10) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/422
* fix(pages): null-out only removed original page leaves, not arbitrary dest targets (flpdf-hn1g.11) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/423
* fix(signatures): proceed on signed full-rewrite like qpdf, drop the refusal (flpdf-hn1g.13) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/424
* fix(signatures): add seen-set to walk_signature_rewrite_field to prevent AcroForm DoS (flpdf-4ydy) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/425
* fix(filters): guard PNG predictor empty-input allocation against DoS (flpdf-te5g) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/426
* fix(objstm): drop dangling trailer refs in non-linearized generate (flpdf-ndjy) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/429
* fix(qdf): bound regenerated xref by object-count completeness, fixing dense-xref DoS + max_num overflow (flpdf-rnnr) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/428
* fix(qdf): tighten fix_qdf to strict 1..N file order now writer is canonical (flpdf-o10m) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/431
* fix(linearize): drop/null-ize dangling & object-0 body refs (flpdf-5apf) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/432
* fix(linearize): resurrect missing-xref array refs as null objects (flpdf-0gyq) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/433
* fix(linearize): classify first-page objects shared via document-level refs (flpdf-8891) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/435
* fix(linearize): classify first-page-direct missing array refs into Part 2 (flpdf-o9im) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/434
* fix(xref): rewrite repair scan to qpdf line-by-line reconstruct — O(n²) DoS (flpdf-m3oe) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/436
* fix(linearize): push inherited page attributes before linearization (flpdf-8wo1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/438
* fix(coverage): scope patch-coverage.sh missing_cov exemption to declaration-only files by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/439
* fix(hn1g.15): --remove-restrictions strips /Perms /DocMDP + AcroForm sig fields (qpdf disableDigitalSignatures parity) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/440
* fix(resources): ever-seen Form XObject traversal fixes exponential-recursion DoS (flpdf-u79t) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/442
* fix(linearize): clone /Page leaves shared across /Pages parents (qpdf cache() parity, flpdf-52md) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/449
* fix(flpdf-zda0): other-page object with others>0 is lc_other (part9), not part7 by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/451
* fix(linearize): override page-tree /Type keys (qpdf 11.9.0 getAllPagesInternal parity, flpdf-nd38 PR1/4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/452
* fix(linearize): default missing leaf /MediaBox to letter/ANSI A (qpdf 11.9.0 parity, flpdf-nd38 PR2/4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/453
* fix(linearize): convert direct /Kids leaf to indirect (qpdf 11.9.0 parity, flpdf-nd38 PR3/4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/454
### Documentation
* docs: cookbook examples + API cross-references [flpdf-9hc.18.9] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/306
* docs(flpdf): verify thread-bead /P remap vs qpdf 11.9.0 duplicate-page (flpdf-77ra) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/322
* docs(flpdf): add threat model and security policy (flpdf-pcor) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/326
* docs(flpdf): mandate qpdf byte-identical mimicry as top-priority pre-v1.0 policy (flpdf-jiw6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/359
### Internal
* fix: bounds-check xref stream offset before slicing (DoS, #304) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/305
* test(flpdf): helper API smoke + round-trip capstone [flpdf-9hc.18.10] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/308
* test(flpdf): cover public helper error paths (fonts, page/annotation helpers) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/311
* test(flpdf): cover xref.rs repair/recovery + strict error arms (flpdf-tq35) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/314
* perf(flpdf): share visited set across extract_pages closure union (flpdf-11lj) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/344
* perf(flpdf): share visited set across merge_documents closure unions (flpdf-kaej) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/346
* test(flpdf): merge trim×+N-rename composition on a secondary non-terminal field (flpdf-2c7k) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/349
* ci(flpdf): gate broken intra-doc links in the quality job (flpdf-80xq) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/352
* test(flpdf): cover linearized /F external-file lone-Flate exclusion outcome (flpdf-2tdg) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/357
* test(flpdf-vvjr.3): verify multi-container outline group_length with K=200 fixture by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/391
* test(linearization): verify-and-close ihb.3 cap-boundary stranded container by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/396
* test(linearization): correct stale SOHT comment now that fmlf is fixed by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/398
* ci(flpdf-3nrm): add PR labeler for release-notes:* labels (phase 1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/427
* ci: add .github/release.yml for release-notes categorization (flpdf-q04y) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/437
* ci(flpdf-0i8y): pin release.yml credential/publish actions to commit SHA by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/441
* test(linearize): pin no-stream page hint-stream byte-parity; +6 gap is DEFLATE-backend, not encoder (flpdf-05jt) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/443
* test(linearize): add write_linearized depth-overflow error-arm test (flpdf-60gv) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/444
* ci(flpdf-6ri8): add dependabot.yml (github-actions + cargo) + harden pr-labeler by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/445
* ci(flpdf-zgvb): dependabot self-labels release-notes:internal + pr-labeler skips dependabot by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/448
* build(deps): bump the github-actions group across 1 directory with 3 updates by @dependabot[bot] in https://github.com/fulgur-rs/flpdf/pull/446
* ci(flpdf-r9ff): restore dependabot "dependencies" label alongside release-notes:internal by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/450
### Other Changes
* QDF: emit length-holders in sequential emission order for idempotence by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/430

## New Contributors
* @dependabot[bot] made their first contribution in https://github.com/fulgur-rs/flpdf/pull/446

**Full Changelog**: https://github.com/fulgur-rs/flpdf/compare/v0.1.6...v0.1.7

## [0.1.6] - 2026-06-07

* fix(outline_dest_remap): saturating /Count accumulation (flpdf-35z) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/273
* feat(default_appearance): /DA parser (font/size/color) [flpdf-9hc.9.3] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/274
* feat(standard_font_metrics): Adobe Core14 glyph width tables [flpdf-9hc.9.4] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/275
* feat(appearance): Tx text-field appearance stream renderer [flpdf-9hc.9.5] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/276
* feat(outline): OutlineDocumentHelper — Pdf::outline() iterable outline tree handle (flpdf-9hc.18.5) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/287
* feat(appearance): Btn checkbox/radio/pushbutton appearance renderer [flpdf-9hc.9.6] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/277
* feat(appearance): Ch combo/list appearance renderer [flpdf-9hc.9.7] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/278
* feat(page_annotation_enum): per-page annotation enumeration + widget→field linkage [flpdf-9hc.9.2] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/279
* feat(page_annotation_flatten): flatten annotations into page content [flpdf-9hc.9.8] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/280
* feat(cli): --flatten-annotations / --generate-appearances / --flatten-rotation [flpdf-9hc.9.10] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/281
* test(cli): observable-equivalence suite for AcroForm/annotation transforms [flpdf-9hc.9.11] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/282
* feat(filters): passthrough codecs + show-stream binary marker (flpdf-9hc.7.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/283
* fix(outline): resolve indirect /Title + decode UTF-16BE titles [flpdf-289y] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/288
* feat(filters): explicit passthrough + LZWEncode-unsupported in dispatch (flpdf-9hc.7.5) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/284
* test(filters): multi-filter chains for LZW/passthrough codecs (flpdf-9hc.7.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/285
* test(cli): --stream-data x {LZW,DCT,JBIG2,JPX,CCITT} coverage (flpdf-9hc.7.7) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/286
* fix(resources): degrade gracefully on undecodable page /Contents [flpdf-s9s] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/289
* fix(cli): requires-password returns 3 for weak-crypto file with correct password (flpdf-63g) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/290
* docs(signed-pdf): add signed-PDF policy & scope doc [flpdf-9hc.22.9] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/291
* docs(rules): add public-API documentation review patterns [flpdf-l90q] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/292
* docs: sweep internal tracker noise from public-API doc comments [flpdf-cmlw] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/294
* fix(linearization): share QPDF_BINARY_MARKER so --linearize emits qpdf marker [flpdf-9hc.30] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/295
* feat(extract): single-page extract primitive [flpdf-5h5.3] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/293
* docs: complete public-API doc — # Errors / # Examples / intra-doc links [flpdf-xvv5] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/297


**Full Changelog**: https://github.com/fulgur-rs/flpdf/compare/v0.1.5...v0.1.6

## [0.1.5] - 2026-06-06

* feat(reader): add borrowed object resolution by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/246
* Refactor internal resolve call sites to borrow objects by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/247
* fix(linearization): match qpdf nbits_shared_identifier formula (flpdf-9hc.20.22) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/248
* fix(linearization): always populate shared_hints to match qpdf (flpdf-vvl) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/249
* fix(json,cli): apply DecodeLevel to inline/file stream payloads (flpdf-5st) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/207
* feat(page_closure): per-page transitive object closure walker by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/250
* feat(page_splice): surgical /Pages /Kids splice with /Count maintenance by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/251
* Add signature field inspection API by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/252
* feat(object_copy): cross-document object copier (renumber + cycle handling) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/253
* [codex] Add signature rewrite impact checks by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/254
* Add AcroForm document helper by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/255
* feat(signatures): /AcroForm /SigFlags read, preserve, surface, clear (flpdf-9hc.22.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/256
* feat(signatures): assert incremental write preserves signed /ByteRange (flpdf-9hc.22.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/259
* Strip signatures with remove-restrictions by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/258
* Refuse full rewrites of signed PDFs by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/257
* CLI: signed-PDF flag plumbing — Error::Signed mapping + AC matrix (flpdf-9hc.22.7) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/260
* docs: add Gemini review pattern rules (.claude/rules) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/262
* fix(signatures): resolve indirect /FT in walk_signature_rewrite_field (flpdf-967) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/264
* Add AcroForm field metadata traversal by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/261
* /Rotate flattening (CTM + box transform) (flpdf-9hc.9.9) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/263
* fix(acroform): bound reference-chain depth in collect_reachable_refs (flpdf-qjx) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/265
* perf(page_closure): use resolve_borrowed in BFS to avoid full clone (flpdf-do3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/266
* feat(name_number_tree): generic name/number tree iteration (flpdf-9hc.18.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/267
* feat(page_labels): PageLabelDocumentHelper + build_number_tree (flpdf-9hc.18.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/268
* docs(flpdf-5h5.8): page-op API rustdoc + runnable examples by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/269
* test(outline_dest_remap): recursion-guard regression tests (flpdf-ypq) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/270
* docs(flpdf): fix broken rustdoc intra-doc links under -D warnings (flpdf-q8w) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/271


**Full Changelog**: https://github.com/fulgur-rs/flpdf/compare/v0.1.4...v0.1.5

## [0.1.4] - 2026-05-30

* flpdf-9hc.12.1: Content stream tokenizer (operators + operands) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/140
* flpdf-9hc.12.2: --normalize-content writer by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/141
* flpdf-9hc.12.3: --coalesce-contents (combine /Contents array) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/142
* flpdf-9hc.12.4: --remove-unreferenced-resources=auto/yes/no by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/143
* flpdf-9hc.12.5: --compress-streams=y/n by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/144
* flpdf-9hc.12.6: --newline-before-endstream emitter by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/145
* flpdf-9hc.12.7: CLI wiring for 5 optimization flags by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/146
* flpdf-9hc.12.8: E2E optimization flag matrix tests by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/147
* [8.1] Page range syntax parser (:odd/:even position-based, qpdf-verified) (flpdf-9hc.8.1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/148
* [8.4] /Rotate manipulation (set/add, i64-normalized) (flpdf-9hc.8.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/161
* [8.2] Page selection plan (single document) (flpdf-9hc.8.2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/150
* [8.5] --rotate flag parser (flpdf-9hc.8.5) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/151
* [8.3] Multi-input page list combiner (flpdf-9hc.8.3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/152
* [8.7] --split-pages chunked output (flpdf-9hc.8.7) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/153
* [8.8] Page tree rebuild after extraction/merge/rotate (flpdf-9hc.8.8) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/154
* [8.6] --collate combinator (round-robin) (flpdf-9hc.8.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/155
* [8.9] Resource pruning on extracted subsets (flpdf-9hc.8.9) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/156
* [8.10] Outline / named-destination remap (indirect/dict/direct forms) (flpdf-9hc.8.10) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/157
* [8.11] AcroForm field preservation across extract (flpdf-9hc.8.11) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/158
* [8.12] CLI: --pages/--rotate/--split-pages/--collate plumbing (flpdf-9hc.8.12) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/159
* [8.13] Tests: page-op matrix vs qpdf 11.9.0 (flpdf-9hc.8.13) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/160
* flpdf-9hc.18.1: PageDocumentHelper (pages traversal/mutation API) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/162
* flpdf-9hc.18.3: PageObjectHelper (per-page typed accessors) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/163
* flpdf-9hc.18.7: FileSpec + EmbeddedFileStream typed helpers by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/164
* flpdf-9hc.18.8: Annotation + FormField typed object helpers by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/165
* [flpdf-9hc.10.1] /Names /EmbeddedFiles name tree reader by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/166
* [flpdf-9hc.10.2] /Names /EmbeddedFiles name tree writer (insert/delete with rebalance) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/167
* [flpdf-9hc.10.3] /Filespec dict construction (/F /UF /Type /EF /Params /Desc /AFRelationship) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/168
* [flpdf-9hc.10.4] Add attachment from disk (FlateDecode, observable-equivalent) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/169
* [flpdf-9hc.10.5] Remove attachment by key (reachability-based GC, /AF cleanup) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/170
* [flpdf-9hc.10.6] List attachments (with --verbose detail) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/176
* [flpdf-9hc.10.7] Show / extract attachment to stdout or file by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/172
* [flpdf-9hc.10.8] Copy attachments from another document (with --prefix) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/173
* [flpdf-9hc.10.9] CLI: --add/-remove/-list/-show/-copy-attachments flags by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/174
* [flpdf-9hc.10.10] Tests: attachment lifecycle round-trip + qpdf cross-check by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/175
* remove_attachment GC: replace ad-hoc exclude-set logic with /Root mark-and-sweep (flpdf-eg3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/177
* page_split: --split-pages=1 emits single-number -N.pdf (qpdf parity, flpdf-s5e) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/178
* Support Unicode attachment filenames by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/179
* ci: mirror fulgur test platform matrix (arm Linux, macOS, coverage) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/180
* flpdf-9hc.13.1: --min-version / --force-version honored on incremental path by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/181
* flpdf-9hc.13.2: default /ID is fresh random per save (ISO 32000-1 §14.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/182
* flpdf-9hc.13.4: --static-id warns it is test-only; pin qpdf byte parity by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/183
* flpdf-9hc.13.5: accept --no-original-object-ids (top-level + rewrite) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/184
* [sub-1] flpdf-9hc.6.1 — Stream decompression in QDF mode (safe filters) + LZWDecode + WriteOptions::qdf by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/196
* [sub-2] flpdf-9hc.6.2 —  Force ObjectStreamMode::Disable in QDF by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/185
* [sub-4] flpdf-9hc.6.4 —  Emit %QDF-1.0 header marker by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/186
* [sub-5] flpdf-9hc.6.5 —  Emit %% Original object ID comments (qpdf wording) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/187
* [sub-6] flpdf-9hc.6.6 —  Force classic xref table in QDF by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/188
* [sub-3] flpdf-9hc.6.3 —  QDF body+trailer formatting (sorted keys, multiline) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/189
* [sub-7] flpdf-9hc.6.7 —  fix_qdf library (Length/xref/Size/startxref repair) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/190
* [sub-12] flpdf-9hc.6.12 —  QDF writer indirect /Length H 0 R + holder by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/191
* [sub-m41] flpdf-m41 —  parser recovers indirect /Length via endstream scan by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/192
* [sub-13] flpdf-9hc.6.13 —  qdf_fix.rs token-aware hardening by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/193
* [sub-8] flpdf-9hc.6.8 —  CLI --qdf flag + qdf-fix subcommand by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/194
* [sub-9] flpdf-9hc.6.9 — QDF round-trip + qdf-fix end-to-end matrix by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/198
* [sub-10] flpdf-9hc.6.10 — QDF framing parity (object-0 suppression + inter-object blank line) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/197
* QDF followups: write_qdf canonical, fix_qdf holder validation, xref-authoritative indirect /Length (flpdf-9hc.24/.25/.27) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/199
* QDF followups 2: per-invocation temp dirs + whole-file QDF detection (flpdf-9hc.26/.28) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/200
* fix(cli): silence --static-id warning on top-level qpdf-shaped alias (flpdf-4x6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/201
* feat(writer): incremental generate-mode ObjStm packing (flpdf-9hc.5.9) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/202
* [flpdf-jcd.4] feat(filters): add PNG predictor encode path by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/203
* [flpdf-jcd.6] feat(writer,cli): add --stream-data flag by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/204
* fix(linearization/plan): propagate /Parent-walk resolve errors (flpdf-ws2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/206
* [flpdf-jcd.7] test: multi-filter chain coverage by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/205
* fix(cli,json_inspect): side-file naming uses bare object number (flpdf-rq1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/208
* fix(test,ci): tolerate qpdf 12 zero-page --check crash, re-enable qpdf on Windows/macOS CI (flpdf-d4k) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/209
* test(compat_matrix_baseline): scope /ID elision to trailer/xref-stream dicts (flpdf-d6j) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/210
* chore(license): align LICENSE-APACHE with canonical Apache 2.0 text by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/212
* feat(linearization): variable-width param dict integers (flpdf-9hc.20.25) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/211
* test(writer): combined-paths regression for incremental Generate ObjStm (flpdf-9hc.5.12) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/213
* test(json-diff): qpdf JSON v2 schema-diff corpus runner (flpdf-9hc.11.14) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/215
* docs(linearization): correct shared-hint table to "1-object-per-group" (M=N) (flpdf-9hc.20.21) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/214
* fix(json-inspect): emit b:<hex> for non-text PDF strings per qpdf JSON v2 by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/216
* feat(linearization): populate per-page content_length hint fields (flpdf-602) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/217
* docs(spec): align core design with shipped decrypt + deferred re-encrypt (flpdf-p64.8) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/218
* feat(security): /Encrypt dictionary builder for V=1/V=2 (flpdf-9hc.4.1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/219
* feat(security): /Encrypt dictionary builder for V=4 CF (flpdf-9hc.4.2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/220
* feat(security): /Encrypt dictionary builder for V=5 R=6 + /Perms blob (flpdf-9hc.4.3 + 4.8 partial) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/221
* Add Object accessor helpers by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/223
* feat(security): writer-side string + stream encryption passes (flpdf-9hc.4.5 + 4.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/222
* Refactor Object accessor callsites by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/225
* Refactor outline_dest_remap callsites to Object accessors by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/226
* Refactor remaining callsites to Object accessors by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/227
* feat(security): writer-side explicit /Crypt filter chain entry (flpdf-9hc.4.7) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/228
* feat(cli): --decrypt flag (qpdf-compatible silent /Encrypt strip) (flpdf-9hc.4.10) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/229
* feat(permissions): typed PermissionsConfig with /P bitfield encode/decode (flpdf-9hc.4.8) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/230
* feat(writer): library-side encrypt-on-write for V=4 AES-128 (flpdf-9hc.4.9 walking skeleton) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/231
* feat(cli): --encrypt for V=4 AES-128 (flpdf-9hc.4.9 CLI surface) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/232
* feat(writer,cli): --static-aes-iv test-only deterministic AES IV (flpdf-9hc.4.13) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/233
* feat(cli,writer): --copy-encryption-from for V=4 AES-128 donors (flpdf-9hc.4.11) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/234
* feat(writer,cli): V=5 R=6 AES-256 encrypt-on-write dispatch (flpdf-9hc.4.9.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/235
* feat(cli): --allow-insecure for V=5 R=6 empty-owner encryption (flpdf-9hc.4.14) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/236
* feat(writer,cli): RC4 writer dispatch — V=1/V=2/V=4 RC4 (flpdf-9hc.4.9.1/.2/.3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/237
* test(cli): flpdf-encrypt → qpdf-decrypt matrix + empty-user edge (flpdf-9hc.4.12, partial) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/238
* feat(cli): --encrypt permission sub-flags for 128/256-bit (flpdf-9hc.4.9.5) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/239
* feat(cli,writer): --encrypt --cleartext-metadata for V=4/V=5 (flpdf-9hc.4.9.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/240
* feat(writer): ObjStm + encryption — encrypt container as single blob (flpdf-9hc.4.16) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/241
* test(writer): xref-stream preserved under --encrypt with --object-streams=disable (flpdf-9hc.4.17) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/242
* feat(pages): PageWalk iterator — consolidate /Pages tree traversal by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/243
* feat(writer,cli): --force-R5 — V=5 R=5 AES-256 writer (flpdf-9hc.4.15) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/244


**Full Changelog**: https://github.com/fulgur-rs/flpdf/compare/v0.1.3...v0.1.4

## [0.1.3] - 2026-05-16

* Move flpdf publish dry-run from CI to release-prepare by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/92
* flpdf-9hc.5.1: ObjStm eligibility predicate (per-object) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/93
* flpdf-9hc.5.2: ObjStm packing planner: group eligible objects into batches by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/94
* flpdf-9hc.5.3: ObjStm body emitter (header pairs + object bodies) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/95
* flpdf-9hc.5.4: ObjStm stream wrapping with /FlateDecode by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/96
* flpdf-9hc.5.5: Mode dispatch: WriteOptions.object_streams field by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/97
* flpdf-9hc.5.6: Writer integration: route eligible objects through ObjStm packer by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/98
* flpdf-9hc.5.7: Force-upgrade xref form to Stream when ObjStm batches are present by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/99
* flpdf-9hc.5.10: CLI: --object-streams=preserve|disable|generate flag by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/100
* flpdf-9hc.5.11: Tests: 3 modes vs multi-ObjStm fixtures + qpdf cross-check by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/101
* Add pages::page_content_bytes helper (flpdf-avm.1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/102
* Add pages::resolve_inherited_resources helper (flpdf-avm.2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/105
* Add Pdf::open_mem / open_mem_owned in-memory openers (flpdf-avm.3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/104
* Fix encode_stream_data Array filter order (flpdf-fh8) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/106
* Add flpdf::json emitter with order-preserving objects (flpdf-9hc.11.1) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/107
* Add qpdf JSON v2 envelope builder (flpdf-9hc.11.2) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/108
* Add pdf_object_to_json + build_qpdf_key (flpdf-9hc.11.3) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/109
* Add /pages serializer (flpdf-9hc.11.4) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/110
* Add /pagelabels serializer + composite build_qpdf_json_v2 (flpdf-9hc.11.5) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/111
* Add /outlines serializer (flpdf-9hc.11.6) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/112
* Add /acroform serializer (flpdf-9hc.11.7) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/116
* Add /attachments serializer (flpdf-9hc.11.8) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/114
* Add /encrypt serializer + owner/user password tracking (flpdf-9hc.11.9) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/115
* Add StreamDataMode for qpdf JSON v2 stream payloads (flpdf-9hc.11.10) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/117
* Add JsonKey + filter_json_keys for --json-key (flpdf-9hc.11.11) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/121
* Add JsonObjectSelector + filter_json_objects (flpdf-9hc.11.12) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/119
* Wire --json and friends into flpdf-cli (flpdf-9hc.11.13) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/120
* flpdf-9hc.5.8.1: LinearizationPlan Part3/Part4 ObjStm batch planner by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/122
* Resilient stacked-merge workflow: design + stacked-merge skill (flpdf-418, flpdf-1oe) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/128
* flpdf-9hc.5.8.2: Thread ObjStm batch plan into linearized Part3/Part4 emission by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/129
* stacked-merge: standardize on --rebase merge + plain rebase (method B) (flpdf-b0o) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/130
* flpdf-9hc.5.8.3: Shared Object Hint Table ObjStm-awareness; defer Part-3 packing by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/124
* flpdf-56u: Split first-page/main xref streams + RenumberMap ObjStm slots by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/125
* flpdf-9hc.5.8.4: ObjStm-aware linearization check; keep Part-3 plain (qpdf-clean) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/126
* flpdf-9hc.5.8.5: Epic acceptance-gate integration tests + factual corrections by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/127
* roborev-fix: apply_static_id values[1] guard + real /E placement assert (504/777 + stale triage) by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/131
* flpdf-9hc.23.2: qpdf-compatible --check exit codes (0/2/3) [stack 1/6] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/132
* flpdf-9hc.3.21: V=5 auth error parity (BadPassword before weak-crypto) [stack 2/6] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/133
* flpdf-9hc.3.20: owner/user password-match test matrix [stack 3/6] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/134
* flpdf-9hc.3.17: encryption inspection CLI subcommands [stack 4/6] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/135
* flpdf-9hc.3.18: rewrite --remove-restrictions [stack 5/6] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/136
* flpdf-9hc.3.19: --password-is-hex-key / --suppress-password-recovery [stack 6/6] by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/137
* Fix release-prepare dry-run failing on uncommitted version bump by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/138


**Full Changelog**: https://github.com/fulgur-rs/flpdf/compare/v0.1.2...v0.1.3

## [0.1.2] - 2026-05-14

* Release automation: release-prepare.yml + release.yml + CHANGELOG seed by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/88
* release: v0.1.1 by @github-actions[bot] in https://github.com/fulgur-rs/flpdf/pull/90

## New Contributors
* @github-actions[bot] made their first contribution in https://github.com/fulgur-rs/flpdf/pull/90

**Full Changelog**: https://github.com/fulgur-rs/flpdf/compare/v0.1.0...v0.1.2

## [0.1.1] - 2026-05-13

* Release automation: release-prepare.yml + release.yml + CHANGELOG seed by @mitsuru in https://github.com/fulgur-rs/flpdf/pull/88


**Full Changelog**: https://github.com/fulgur-rs/flpdf/compare/v0.1.0...v0.1.1

## [0.1.0] - 2026-05-13

### Added

- Initial release: pure-Rust PDF toolkit modeled on qpdf, providing a reader
  (`Pdf::open`, `pages::page_refs`, `fonts::font_entries`,
  `filters::decode_stream_data`), an incremental writer (`write_pdf`,
  `write_qdf`), and a diagnostics pass (`check_reader`).
- `flpdf-cli` binary with `pages`, `dump-object`, `qdf`, `rewrite`,
  `show-info`, `show-catalog`, `show-metadata`, `show-stream` subcommands,
  mirroring the qpdf-equivalent inspection and rewrite surface.
- Encrypted-PDF support via Standard handler V1/V2/V4/V5 (RC4 / AES) behind
  the `--password` family of CLI flags.
- Linearization writer with hint stream generation.
- Optional `qpdf-zlib-compat` feature for byte-identical FlateDecode output
  against qpdf's `compress2()`.
