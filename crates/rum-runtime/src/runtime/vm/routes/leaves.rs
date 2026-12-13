//! Ordinary Build routes, grouped by the catalog that supplies the handler.
//! These are ownership declarations, not registrations or primitive opcodes.
//! Existing instruction, scope, cursor and native owners keep their slots.

pub(super) const ARITHMETIC: &[&str] = &[
    "Abs",
    "Ceiling",
    "Commonest",
    "Denominator",
    "Factorial",
    "Factorial2",
    "Floor",
    "FractionalPart",
    "GCD",
    "IntegerPart",
    "LCM",
    "Max",
    "MinMax",
    "Minus",
    "Numerator",
    "PowerMod",
    "Quantile",
    "Quotient",
    "Round",
    "Sign",
];

pub(super) const COMBINATORICS: &[&str] = &[
    "BernoulliB",
    "Binomial",
    "CatalanNumber",
    "Fibonacci",
    "Multinomial",
    "PartitionsP",
    "PartitionsQ",
    "Pochhammer",
    "StirlingS1",
    "StirlingS2",
    "Subfactorial",
];

// IntegerReverse, DigitCount, PrimeNu, PrimeOmega and NextPrime have
// handler-specific threading (DigitCount threads only its first argument).
// They forward the child evaluation as their entire result; changing the
// Listable attribute here would also move threading ahead of definitions.
pub(super) const INTEGER_DIGITS: &[&str] = &[
    "DigitCount",
    "FromDigits",
    "IntegerDigits",
    "IntegerLength",
    "IntegerReverse",
];
pub(super) const NUMBER_THEORY: &[&str] = &[
    "DivisorSigma",
    "Divisors",
    "EulerPhi",
    "MoebiusMu",
    "NextPrime",
    "Prime",
    "PrimeNu",
    "PrimeOmega",
    "PrimePi",
];

pub(super) const POLYNOMIALS: &[&str] = &[
    "Coefficient",
    "CoefficientList",
    "Expand",
    "Factor",
    "Together",
];

pub(super) const LOGIC: &[&str] = &[
    "EqualTo",
    "Equivalent",
    "GreaterEqualThan",
    "GreaterThan",
    "Implies",
    "Inequality",
    "LessEqualThan",
    "LessThan",
    "SameAs",
    "UnequalTo",
    "Xor",
];
pub(super) const PREDICATES: &[&str] = &[
    "AlgebraicIntegerQ",
    "AlphabeticOrder",
    "AtomQ",
    "Between",
    "Boole",
    "BooleanQ",
    "CoprimeQ",
    "DateObjectQ",
    "ListQ",
    "MachineNumberQ",
    "Negative",
    "NonNegative",
    "NonPositive",
    "NumberQ",
    "NumericQ",
    "NumericalOrder",
    "Order",
    "PolynomialExpressionQ",
    "PolynomialQ",
    "Positive",
    "PossibleZeroQ",
    "PrimeQ",
    "RationalExpressionQ",
    "RealValuedNumberQ",
    "RealValuedNumericQ",
    "StringQ",
    "TimeObjectQ",
    "TrueQ",
    "UnsameQ",
];

// These handlers build or rehead syntax. FinishCall, not a native callback
// loop, is responsible for evaluating the result.
pub(super) const THREADING: &[&str] = &["Thread"];
pub(super) const FUNCTIONAL: &[&str] = &[
    "Composition",
    "CurryApplied",
    "MapApply",
    "OperatorApplied",
    "ReverseApplied",
    "RightComposition",
];
pub(super) const STRUCTURE: &[&str] = &[
    "ConstantArray",
    "Delete",
    "Drop",
    "Flatten",
    "FullForm",
    "Insert",
    "Join",
    "LeafCount",
    "Most",
    "PadLeft",
    "PadRight",
    "Partition",
    "Permutations",
    "Rest",
    "Subsets",
    "TakeDrop",
    "TakeList",
    "Transpose",
    "Tuples",
];
pub(super) const STRUCTURE_ORDERING: &[&str] = &[
    "BinarySearch",
    "Construct",
    "Duplicates",
    "Prepend",
    "Riffle",
];

pub(super) const ASSOCIATIONS: &[&str] = &[
    "AssociationKeyDeflatten",
    "AssociationKeyFlatten",
    "AssociationQ",
    "KeyDrop",
    "KeyExistsQ",
    "KeyFreeQ",
    "KeyMemberQ",
    "KeyTake",
    "MissingQ",
];
pub(super) const ASSOCIATIONS_TRANSFORM: &[&str] = &[
    // Finite target levels can read a delayed RHS. The stdlib's typed
    // suspension frame retains the traversal until the predicate returns.
    "DeleteMissing",
    "JoinAcross",
    "KeyComplement",
    "KeyIntersection",
    "KeyValuePattern",
    "PositionIndex",
];

pub(super) const CSV: &[&str] = &["FromCsv", "ToCsv"];
pub(super) const INI: &[&str] = &["FromIni", "ToIni"];
pub(super) const JSON: &[&str] = &["FromJson", "ToJson"];
pub(super) const TOML: &[&str] = &["FromToml", "ToToml"];
pub(super) const YAML: &[&str] = &["FromYaml", "ToYaml"];
pub(super) const BYTES: &[&str] = &[
    "ByteArrayQ",
    "ByteArrayToString",
    "FromBase64",
    "FromHexString",
    "ToBase64",
    "ToHexString",
];
// Optional stdlib registrations (bytes and string text). Like any absent
// spec they remain symbolic in a session without the hash feature.
pub(super) const DIGESTS: &[&str] = &["Crc32", "Hash", "Md5", "Sha1", "Sha256", "Sha512"];

pub(super) const STRINGS: &[&str] = &[
    "Capitalize",
    "Decapitalize",
    "DecimalString",
    "FileBaseName",
    "FileExtension",
    "FileNameSplit",
    "HtmlEscape",
    "Row",
    "ShellQuote",
    "ShellSplit",
    "StringDedent",
    "StringExpandTabs",
    "StringForm",
    "StringReverse",
    "ToLowerCase",
];
pub(super) const STRINGS_MATCH: &[&str] = &[
    "Characters",
    "DigitQ",
    "LetterQ",
    "LowerCaseQ",
    "StringDrop",
    "StringPart",
    "StringTake",
    "StringTakeDrop",
    "UpperCaseQ",
];
pub(super) const STRINGS_TEXT: &[&str] = &[
    "Alphabet",
    "AlphabeticSort",
    "CharacterCounts",
    "Diff",
    "EditDistance",
    "HammingDistance",
    "LongestCommonSubsequence",
    "Nearest",
    "Pluralize",
    "RemoveDiacritics",
    "RumTokens",
    "SequenceAlignment",
    "StringLines",
    "StringPadLeft",
    "StringPadRight",
    "StringRiffle",
    "StringTemplate",
    "StringToByteArray",
    "SyntaxQ",
    "TextString",
    "TextWords",
    "ToCharacterCode",
    "TokenizeWith",
];

// Session effects and providers use the live spec; e.g. pure dates and
// seeded draws do not require the Clock and Random capabilities.
pub(super) const DATETIME: &[&str] = &[
    "DateDifference",
    "DateList",
    "DatePlus",
    "DateString",
    "DayOfWeek",
    "DaysInMonth",
    "FromDateList",
    "FromDateString",
    "LeapYearQ",
];
pub(super) const RANDOM: &[&str] = &[
    "RandomBytes",
    "RandomChoice",
    "RandomPassword",
    "RandomSample",
    "RandomString",
    "RandomUuid",
    "ReseedRandom",
    "UuidQ",
];
pub(super) const DEBUG: &[&str] = &[
    "AbsoluteTime",
    "ByteCount",
    "MaxMemoryUsed",
    "MemoryInUse",
    "Short",
];
pub(super) const CONTEXTS: &[&str] = &[
    "Context",
    "Contexts",
    "DirectoryName",
    "FileNameJoin",
    "FileNameTake",
    "FileNames",
    "FindFile",
    "NameQ",
    "ParentDirectory",
    "Save",
    "SymbolName",
];
pub(super) const SYMBOLS: &[&str] = &[
    "ArgumentsOptions",
    "CheckArguments",
    "Definition",
    "Information",
    "MessageDefinitions",
    "MessageTags",
    "Messages",
    "Protect",
    "Remove",
    "SyntaxInformation",
];
pub(super) const SCOPING: &[&str] = &["Unique"];
// Failsafe itself constructs a wrapper; this does not grant a callable ABI.
pub(super) const CONTROL: &[&str] = &["ExceptionTypes", "Failsafe", "TerminatedEvaluation"];
