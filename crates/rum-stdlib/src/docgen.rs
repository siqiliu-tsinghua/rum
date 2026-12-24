use std::collections::BTreeSet;

use rum_runtime::kernel_api::{Attribute, BuiltinSpec, Capability, Session};

use crate::install_core;

pub const REGEN_COMMAND: &str = "cargo run -p rum-stdlib --bin generate-builtin-reference";

const SUMMARY_OVERRIDES: &[(&str, &str)] = &[
    (
        "ByteCount",
        "Returns a deterministic structural memory-size proxy for an expression.",
    ),
    (
        "Set",
        "Assigns an immediate value to a symbol, pattern or single Part path.",
    ),
];

pub const LIMITS: &[(&str, &str)] = &[
    (
        "AbsoluteTime",
        "the timestamp contract is exact rational seconds since the Unix epoch 1970-01-01T00:00:00Z.",
    ),
    (
        "BeginPackage",
        "the no-dependency form performs no I/O and stays Pure; the dependency-list form BeginPackage[ctx, {deps}] loads each dependency via Needs, which transitively requires Capability::FileRead and is denied (the load fails closed) under a policy that does not allow it.",
    ),
    (
        "DeclarePackage",
        "registering a stub context performs no I/O and stays Pure; it installs a deferred autoload, so evaluating a declared symbol later loads the package via Needs, which transitively requires Capability::FileRead and is denied (fails closed) under a policy that does not allow it.",
    ),
    (
        "Count",
        "supports the Wolfram Language-documented operator form Count[patt][expr], equivalent to Count[expr, patt].",
    ),
    (
        "FreeQ",
        "supports the Wolfram Language-documented operator form FreeQ[patt][expr], equivalent to FreeQ[expr, patt].",
    ),
    (
        "MemberQ",
        "supports the Wolfram Language-documented operator form MemberQ[patt][expr], equivalent to MemberQ[expr, patt].",
    ),
    (
        "Part",
        "in an immediate assignment, each List takes a positive machine-sized position. An Association takes a signed nonzero machine-sized value position, a string or a unary system `Key[expr]`. Only a missing final key can append.",
    ),
    (
        "Set",
        "`a[[selectors]] = rhs` evaluates the right-hand side first, then the selectors once from left to right. It replaces one value in the current List or Association. A failed path returns the right-hand side and emits a diagnostic. See [immediate Part assignment](../guide/evaluation.md#immediate-part-assignment).",
    ),
    (
        "Position",
        "supports the Wolfram Language-documented operator form Position[patt][expr], equivalent to Position[expr, patt].",
    ),
    (
        "DateDifference",
        "supports only fixed-duration units Seconds, Minutes, Hours, Days, and Weeks; calendar Months and Years are outside the folk date/time subset.",
    ),
    (
        "DateList",
        "uses UTC, the proleptic Gregorian calendar, and no leap seconds.",
    ),
    (
        "DatePlus",
        "supports only fixed-duration units Seconds, Minutes, Hours, Days, and Weeks; calendar Months and Years are outside the folk date/time subset.",
    ),
    (
        "DateString",
        "renders ISO 8601 UTC only; non-integer seconds are rendered only when their exact rational value has a terminating decimal expansion. The two-argument form DateString[date, fmt] accepts fmt \"ISODateTime\" (default, full UTC timestamp), \"ISODate\" (date only), or \"ISOTime\" (time only).",
    ),
    (
        "DayOfWeek",
        "the two-argument form DayOfWeek[date, sel] accepts sel \"Name\" (default weekday symbol) or \"ISOInteger\" (Monday=1 through Sunday=7).",
    ),
    (
        "DecimalString",
        "uses exact integer/rational arithmetic only, rounds half away from zero, and always emits exactly n fractional digits.",
    ),
    (
        "DeleteDuplicates",
        "the custom binary-test form performs pairwise O(n^2) representative comparisons and keeps the first representative.",
    ),
    (
        "BinarySearch",
        "assumes the input List is sorted ascending under rum's canonical order and does not validate sortedness; incomparable values under that order are treated as not found.",
    ),
    (
        "FileExtension",
        "dotfiles such as .bashrc have no extension; only the final slash-separated path component is inspected.",
    ),
    (
        "FileNames",
        "supports ASCII path strings in this folk subset and uses only provider-mediated directory enumeration; recursive walks do not detect symlink loops beyond the requested depth and the fixed 100000-entry traversal cap.",
    ),
    (
        "FileNameSplit",
        "treats / as the documented separator, emits an absolute leading / as its own component, and skips repeated or trailing separators.",
    ),
    (
        "Md5",
        "intended only for interoperability and checksums; it is not collision-resistant.",
    ),
    (
        "Names",
        "SpellingCorrection is currently supported only at its False default; any other effective value emits Names::optval and leaves the call inert.",
    ),
    (
        "Once",
        "uses deterministic session-local caching and performs no clock reads. ExpirationDate accepts only None; PersistenceTime accepts None (cache) or integer 0 (no cache). Other effective values emit Once::pers and leave the held call inert.",
    ),
    (
        "Crc32",
        "computes the IEEE CRC-32 checksum for integrity and interoperability, not security; it is not collision-resistant.",
    ),
    (
        "DumpSave",
        "writes a textual dump format; it is not a binary image.",
    ),
    (
        "Factor",
        "handles rational-coefficient polynomial expressions; current factorization extracts monomial factors and recursively splits discovered linear factors.",
    ),
    (
        "FromCsv",
        "parses RFC 4180-style text into String fields only; plain rows may be ragged, while Headers -> True rejects duplicate headers and ragged data rows. Delimiter must be one non-quote, non-newline character.",
    ),
    (
        "FromDateList",
        "uses UTC, the proleptic Gregorian calendar, and no leap seconds; validates the date list and is the inverse of DateList.",
    ),
    (
        "FromDateString",
        "accepts only the documented ISO 8601 subset with optional Z or fixed +/-HH:MM offsets; there is no time-zone database and no leap-second support.",
    ),
    (
        "FromIni",
        "implements rum's documented INI dialect only: whole-line ;/# comments, [section] headers, key = value lines, trimmed keys/values, verbatim values, no nesting, no multiline values, and no inline comments.",
    ),
    (
        "FromToml",
        "implements rum's documented TOML 1.0 folk subset only: tables, arrays-of-tables, inline tables, strings, exact integers/decimals, booleans, and date/time tokens; inf/nan and unsupported TOML surface fail closed. Offset date-times decode as exact Unix-second instants, while local dates/times decode as Lists.",
    ),
    (
        "FromXml",
        "parses a value-oriented XML element tree only: declaration syntax is validated but not represented, comments are dropped, CDATA becomes text, namespaces remain verbatim, whitespace-only runs around element content are dropped, and DTD/DOCTYPE declarations are deliberately rejected.",
    ),
    (
        "FromYaml",
        "implements rum's documented YAML sane block subset only: block mappings and sequences, plain and quoted scalars, literal | and |- blocks, comments, and empty flow {} / []; anchors, aliases, tags, directives, document markers, merge keys, folded blocks, non-empty flow collections, duplicate keys, tabs in indentation, and ambiguous same-indent collection mixes fail closed.",
    ),
    (
        "Prime",
        "uses a bounded integer-work budget and sieve-based prime generation for supported exact positive integer indices.",
    ),
    (
        "PrimePi",
        "uses a bounded integer-work budget and sieve-based counting after flooring exact rational inputs.",
    ),
    ("PrimeQ", "uses direct trial division over exact integers."),
    (
        "RandomBytes",
        "draws directly from the host entropy provider, not from the deterministic session PRNG.",
    ),
    (
        "RandomChoice",
        "uses the deterministic session PRNG; it is not cryptographic. RandomChoice[list, {n1, n2, ...}] returns a nested array of those dimensions. RandomChoice[weights -> elements] draws each element with probability proportional to its exact non-negative weight.",
    ),
    (
        "RandomInteger",
        "uses the deterministic session PRNG with rejection sampling for unbiased exact integers; it is not cryptographic. There is no RandomReal in the current exact-number boundary. RandomInteger[spec, {n1, n2, ...}] returns a nested array of those dimensions.",
    ),
    (
        "RandomPassword",
        "uses the host entropy provider directly with rejection sampling over the alphabet size to avoid modulo bias; it is not affected by SeedRandom or BlockRandom. The default alphabet is the 62-character A-Za-z0-9 set. Alphabet strings are read as code points, and duplicate code points weight the draw. RandomPassword[n, opts...] and RandomPassword[alphabet, n, opts...] accept string-keyed policy rules \"Require\" -> {group, ...}, \"NoAdjacentRepeats\" -> True|False, \"Exclude\" -> {substr, ...}, and \"IgnoreCase\" -> True|False. Require groups are exact character sets and must be non-empty subsets of the alphabet; IgnoreCase affects only Exclude matching. NoAdjacentRepeats forbids identical adjacent characters only, not sequential runs. Policy sampling draws whole candidate passwords uniformly from alphabet^n and accepts only candidates satisfying every constraint, so accepted outputs are uniform over the satisfying set. Unsatisfied policies fail closed after 10000 attempts.",
    ),
    (
        "RandomSample",
        "uses the deterministic session PRNG; it is not cryptographic.",
    ),
    (
        "RandomString",
        "uses the deterministic session PRNG with rejection sampling over the alphabet size; it is not cryptographic. The default alphabet is the 62-character A-Za-z0-9 set. Alphabet strings are read as code points, and duplicate code points weight the draw.",
    ),
    (
        "RandomUuid",
        "uses the deterministic session PRNG and is reproducible under the same seed; use an entropy reseed first when global uniqueness matters.",
    ),
    (
        "Repeated",
        "bounded forms accept n, {n}, and {min, max}, where counts are non-negative and max may be Infinity. Zero bounds are valid and can produce zero-width matches; malformed bounds emit Repeated::range and leave the consuming call inert.",
    ),
    (
        "RepeatedNull",
        "bounded forms accept n, {n}, and {min, max}, where counts are non-negative and max may be Infinity. Zero bounds are valid and can produce zero-width matches; malformed bounds emit RepeatedNull::range and leave the consuming call inert.",
    ),
    (
        "ReplaceAll",
        "traverses held positions. RuleDelayed right-hand sides are binding-substituted and inserted unevaluated. During parent reconstruction, a changed argument whose whole replacement is Sequence splices unless the parent has SequenceHold or HoldAllComplete; an unchanged literal Sequence stays nested, and a top-level replacement has no parent to splice into.",
    ),
    (
        "ReplaceAt",
        "RuleDelayed right-hand sides are binding-substituted and inserted unevaluated; only subsequent evaluation of the fully rebuilt result evaluates an inserted right-hand side in an unheld position.",
    ),
    (
        "ReplacePart",
        "RuleDelayed right-hand sides are binding-substituted and inserted unevaluated; only subsequent evaluation of the fully rebuilt result evaluates an inserted right-hand side in an unheld position. Span positions reuse Part's span selection semantics; structurally valid missing exact or Span positions are ignored, while malformed Span shapes fail closed.",
    ),
    (
        "ReseedRandom",
        "reseeds the session PRNG from host entropy; requires Capability::Random and is denied under sandboxed().",
    ),
    (
        "SeedRandom",
        "uses xoshiro256** with splitmix64 seed expansion; exact integer seeds fold magnitude bytes through splitmix64, with a sign tag for negative seeds.",
    ),
    (
        "Sequence",
        "during rule right-hand-side substitution, literal Sequence calls are preserved for subsequent evaluation, while a Sequence value bound directly to a pattern variable splices structurally at its argument site.",
    ),
    (
        "Sha1",
        "intended only for interoperability and checksums; it is not collision-resistant.",
    ),
    (
        "ShellSplit",
        "implements only whitespace splitting, single and double quotes, and backslash escapes outside single quotes; expansion, globbing, command substitution, and short-option parsing are outside this text utility.",
    ),
    (
        "ToCsv",
        "renders only String fields from list rows or String-keyed Association rows; Association rows imply a header row and must share the same keys. Delimiter must be one non-quote, non-newline character.",
    ),
    (
        "ToIni",
        "renders only Association-of-Associations with String section names, keys, and values; unrepresentable names, multiline values, whitespace-trimming value loss, and an empty default section fail closed.",
    ),
    (
        "Tally",
        "the custom binary-test form performs pairwise O(n^2) representative comparisons and uses the first element of each class as representative.",
    ),
    (
        "ToToml",
        "renders only top-level Associations with String keys, exact integers, terminating rationals, booleans, strings, Lists, nested Associations, and Lists of Associations; nested Associations use sub-table headers unless inline form is required to preserve same-level key order. It never synthesizes TOML datetime syntax, so date Lists and timestamps encode as arrays or numbers.",
    ),
    (
        "ToXml",
        "renders only well-formed XmlElement[tag_String, attrs_Association, children_List] trees with String attributes and String/XmlElement children; names use the documented ASCII XML-name subset, compact output is default, and Indent pretty-prints only element-only content.",
    ),
    (
        "ToYaml",
        "renders only Associations with String keys, Lists, exact integers, terminating rationals, True, False, Null, and Strings; safe plain strings use the documented Norway-safe rule, other strings are double-quoted or literal blocks, and unsupported YAML surface is never synthesized.",
    ),
    (
        "StringDedent",
        "computes the common leading whitespace from non-blank lines; blank and whitespace-only lines do not determine the prefix.",
    ),
    (
        "StringForm",
        "returns a String eagerly rather than a lazy display wrapper; a backslash before a backtick emits a literal backtick, and missing or malformed placeholders emit StringForm::slot and leave the call inert.",
    ),
    (
        "StringIndent",
        "does not prefix empty or whitespace-only lines.",
    ),
    (
        "StringWrap",
        "normalizes input whitespace runs to single spaces while wrapping; it does not preserve original spacing inside wrapped text.",
    ),
    (
        "PadLeft",
        "does not support the margin argument; list dimensions apply to rectangular nested lists only.",
    ),
    (
        "PadRight",
        "does not support the margin argument; list dimensions apply to rectangular nested lists only.",
    ),
    (
        "Partition",
        "supports flat positive scalar size/offset forms; aligned forms use positive {kL, kR}, prepend kL - 1 fill positions, stop at the first d-stepped block where the final item appears at position >= kR, use cyclic list padding when padding is omitted, and use ragged no-padding output for {}.",
    ),
    (
        "Riffle",
        "supports one separator with optional positive interval or {imin, imax, di} insertion-position specs; list-separator forms are outside the current contract.",
    ),
    (
        "StringLines",
        "splits only on LF and CRLF; one trailing newline is discarded while interior empty lines are preserved.",
    ),
    (
        "UrlParse",
        "without \"DefaultScheme\", accepts only a strict scheme://host[:port][/path][?query][#fragment] shape with an ASCII scheme and decimal port; with \"DecodeQuery\" -> True, query text is decoded as application/x-www-form-urlencoded data.",
    ),
    (
        "ParseArgs",
        "recognizes --key=value options, bare --flag flags, and -- as the end of option parsing; \"ShortOptions\" -> True recognizes single-dash flag clusters but does not support attached values.",
    ),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltinReference {
    pub markdown: String,
    pub entry_count: usize,
}

pub fn generate_builtin_reference() -> Result<BuiltinReference, String> {
    let specs = installed_builtin_specs();
    validate_limits(&specs)?;

    let mut markdown = String::new();
    push_header(&mut markdown, specs.len());

    for spec in &specs {
        push_entry(&mut markdown, spec)?;
    }

    Ok(BuiltinReference {
        markdown,
        entry_count: specs.len(),
    })
}

pub fn installed_builtin_specs() -> Vec<BuiltinSpec> {
    let mut session = Session::new();
    install_core(&mut session);

    let mut specs = session
        .registered_builtin_specs()
        .copied()
        .collect::<Vec<_>>();
    specs.sort_by(|left, right| left.name.cmp(right.name));
    specs
}

pub fn validate_limits(specs: &[BuiltinSpec]) -> Result<(), String> {
    let names = specs.iter().map(|spec| spec.name).collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();

    for (name, _) in LIMITS {
        if !seen.insert(*name) {
            return Err(format!("duplicate limits note for builtin `{name}`"));
        }

        if !names.contains(name) {
            return Err(format!(
                "limits note names `{name}`, but no installed builtin has that name"
            ));
        }
    }

    Ok(())
}

fn push_header(markdown: &mut String, entry_count: usize) {
    markdown.push_str("# Builtin Reference\n\n");
    markdown
        .push_str("Generated from the installed `rum` builtin registry. Do not edit by hand.\n\n");
    markdown.push_str(&format!("Builtin count: {entry_count}\n\n"));
    markdown.push_str(&format!("Regenerate with `{REGEN_COMMAND}`.\n\n"));
}

fn push_entry(markdown: &mut String, spec: &BuiltinSpec) -> Result<(), String> {
    markdown.push_str(&format!("### {}\n\n", spec.name));
    let summary = SUMMARY_OVERRIDES
        .iter()
        .find_map(|(name, summary)| (*name == spec.name).then_some(*summary))
        .unwrap_or(spec.summary);
    markdown.push_str(summary);
    markdown.push_str("\n\n");
    markdown.push_str(&format!(
        "- Attributes: {}\n",
        render_attributes(spec.attributes)
    ));
    markdown.push_str(&format!(
        "- Capability: `{}`\n",
        render_capability(spec.capability)
    ));

    if let Some((_, note)) = LIMITS.iter().find(|(name, _)| *name == spec.name) {
        markdown.push_str(&format!("- Limits: {note}\n"));
    }

    if !spec.messages.is_empty() {
        markdown.push_str("- Messages:\n");
        for message in spec.messages {
            markdown.push_str(&format!(
                "  - {}::{} — {}\n",
                spec.name, message.tag, message.template
            ));
        }
    }

    markdown.push('\n');
    Ok(())
}

fn render_attributes(attributes: rum_runtime::kernel_api::AttributeSet) -> String {
    let names = attributes.iter().map(render_attribute).collect::<Vec<_>>();

    if names.is_empty() {
        "`None`".to_string()
    } else {
        names
            .into_iter()
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn render_attribute(attribute: Attribute) -> &'static str {
    match attribute {
        Attribute::HoldAllComplete => "HoldAllComplete",
        Attribute::HoldAll => "HoldAll",
        Attribute::HoldFirst => "HoldFirst",
        Attribute::HoldRest => "HoldRest",
        Attribute::SubValuesHoldAll => "SubValuesHoldAll",
        Attribute::SequenceHold => "SequenceHold",
        Attribute::Listable => "Listable",
        Attribute::NHoldAll => "NHoldAll",
        Attribute::NumericFunction => "NumericFunction",
        Attribute::Orderless => "Orderless",
        Attribute::Flat => "Flat",
        Attribute::OneIdentity => "OneIdentity",
        Attribute::NonThreadable => "NonThreadable",
        Attribute::Protected => "Protected",
        Attribute::ReadProtected => "ReadProtected",
        Attribute::Temporary => "Temporary",
    }
}

fn render_capability(capability: Capability) -> &'static str {
    match capability {
        Capability::Pure => "Pure",
        Capability::FileRead => "FileRead",
        Capability::FileWrite => "FileWrite",
        Capability::Clock => "Clock",
        Capability::Random => "Random",
        Capability::Diagnostic => "Diagnostic",
        Capability::Process => "Process",
        Capability::Interactive => "Interactive",
    }
}
