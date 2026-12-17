//! Error types and the JSONata error-code catalog.

use std::fmt;

macro_rules! codes {
    ($($name:ident = $text:literal),* $(,)?) => {
        /// Stable JSONata error code.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum ErrorCode {
            $(
                #[doc = $text]
                $name
            ),*
        }
        impl ErrorCode {
            /// Returns the four-character code string (for example `"T2001"`).
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(ErrorCode::$name => $text),*
                }
            }
            /// Parses a code string, returning `None` for unknown codes.
            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some(ErrorCode::$name),)*
                    _ => None,
                }
            }
        }
    };
}

codes! {
    S0101 = "S0101", S0102 = "S0102", S0103 = "S0103", S0104 = "S0104",
    S0105 = "S0105", S0106 = "S0106", S0107 = "S0107", S0108 = "S0108",
    S0201 = "S0201", S0202 = "S0202", S0203 = "S0203", S0204 = "S0204",
    S0205 = "S0205", S0206 = "S0206", S0207 = "S0207", S0208 = "S0208",
    S0209 = "S0209", S0210 = "S0210", S0211 = "S0211", S0212 = "S0212",
    S0213 = "S0213", S0214 = "S0214", S0215 = "S0215", S0216 = "S0216",
    S0217 = "S0217", S0300 = "S0300", S0301 = "S0301", S0302 = "S0302",
    S0401 = "S0401", S0402 = "S0402", S0500 = "S0500",
    T0410 = "T0410", T0411 = "T0411", T0412 = "T0412",
    D1001 = "D1001", D1002 = "D1002", T1003 = "T1003", D1004 = "D1004",
    T1005 = "T1005", T1006 = "T1006", T1007 = "T1007", T1008 = "T1008",
    D1009 = "D1009", D1010 = "D1010", T1010 = "T1010", D1011 = "D1011",
    D1012 = "D1012", D1013 = "D1013", D1014 = "D1014",
    T2001 = "T2001", T2002 = "T2002", T2003 = "T2003", T2004 = "T2004",
    D2005 = "D2005", T2006 = "T2006", T2007 = "T2007", T2008 = "T2008",
    T2009 = "T2009", T2010 = "T2010", T2011 = "T2011", T2012 = "T2012",
    T2013 = "T2013", D2014 = "D2014", D2015 = "D2015", D2016 = "D2016",
    D3001 = "D3001", D3010 = "D3010", D3011 = "D3011", D3012 = "D3012",
    D3020 = "D3020", D3030 = "D3030", D3040 = "D3040", D3050 = "D3050",
    D3060 = "D3060", D3061 = "D3061", D3070 = "D3070", D3080 = "D3080",
    D3081 = "D3081", D3082 = "D3082", D3083 = "D3083", D3084 = "D3084",
    D3085 = "D3085", D3086 = "D3086", D3087 = "D3087", D3088 = "D3088",
    D3089 = "D3089", D3090 = "D3090", D3091 = "D3091", D3092 = "D3092",
    D3093 = "D3093", D3100 = "D3100", D3110 = "D3110", D3120 = "D3120",
    D3121 = "D3121", D3130 = "D3130", D3131 = "D3131", D3132 = "D3132",
    D3133 = "D3133", D3134 = "D3134", D3135 = "D3135", D3136 = "D3136",
    D3137 = "D3137", D3138 = "D3138", D3139 = "D3139", D3140 = "D3140",
    D3141 = "D3141", D3142 = "D3142",
    U1002 = "U1002", U1003 = "U1003", U1004 = "U1004", U1005 = "U1005",
    D2001 = "D2001", D2002 = "D2002", U0000 = "U0000",
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A JSON-like value carried by an error's token/value fields.
#[derive(Clone, Debug, PartialEq)]
pub enum ErrorValue {
    /// JSON `null`.
    Null,
    /// A boolean value.
    Bool(bool),
    /// A JavaScript-style number.
    Number(f64),
    /// WTF-8 string bytes.
    String(Vec<u8>),
    /// Already-encoded compact JSON, preserving exact numbers.
    Json(Vec<u8>),
    /// A regular expression token.
    Regex,
}

/// Stage at which an error was produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorPhase {
    /// Parsing or compiling the expression.
    Compile,
    /// Decoding the input JSON or bindings.
    Input,
    /// Evaluating the expression.
    Evaluate,
}

impl fmt::Display for ErrorValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorValue::Null => f.write_str("null"),
            ErrorValue::Bool(b) => write!(f, "{b}"),
            ErrorValue::Number(n) => write!(f, "{n}"),
            ErrorValue::String(b) => f.write_str(&String::from_utf8_lossy(b)),
            ErrorValue::Json(b) => f.write_str(&String::from_utf8_lossy(b)),
            ErrorValue::Regex => f.write_str("{}"),
        }
    }
}

/// One engine error: a stable code plus the reference implementation's
/// optional diagnostic fields.
#[derive(Clone, Debug, Default, PartialEq)]
struct ErrorExtra {
    value2: Option<ErrorValue>,
    type_name: Option<Vec<u8>>,
    function_name: Option<Vec<u8>>,
    message: Option<String>,
    raw_message: Option<Vec<u8>>,
}

/// One engine error: a stable code plus the reference implementation's
/// optional diagnostic fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    /// Stable error code.
    pub code: ErrorCode,
    /// UTF-16 code unit offset in the expression.
    pub position: Option<u32>,
    /// Token at the error position.
    pub token: Option<ErrorValue>,
    /// Primary offending value.
    pub value: Option<ErrorValue>,
    pub(crate) index: Option<u32>,
    pub(crate) phase: ErrorPhase,
    extra: Option<Box<ErrorExtra>>,
}

impl Error {
    /// Creates an evaluation error with a code and no fields.
    pub(crate) fn new(code: ErrorCode) -> Self {
        Error {
            code,
            position: None,
            token: None,
            value: None,
            index: None,
            phase: ErrorPhase::Evaluate,
            extra: None,
        }
    }

    fn extra(&self) -> Option<&ErrorExtra> {
        self.extra.as_deref()
    }

    fn extra_mut(&mut self) -> &mut ErrorExtra {
        self.extra
            .get_or_insert_with(|| Box::new(ErrorExtra::default()))
    }

    pub(crate) fn set_value2(&mut self, value: Option<ErrorValue>) {
        self.extra_mut().value2 = value;
    }

    pub(crate) fn set_type_name(&mut self, name: Vec<u8>) {
        self.extra_mut().type_name = Some(name);
    }

    pub(crate) fn set_function_name(&mut self, name: Vec<u8>) {
        self.extra_mut().function_name = Some(name);
    }

    pub(crate) fn set_message_text(&mut self, message: String) {
        self.extra_mut().message = Some(message);
    }

    pub(crate) fn set_raw_message(&mut self, message: Vec<u8>) {
        self.extra_mut().raw_message = Some(message);
    }

    pub(crate) fn compile(code: ErrorCode, position: Option<u32>) -> Self {
        let mut e = Error::new(code);
        e.position = position;
        e.phase = ErrorPhase::Compile;
        e
    }

    /// Returns the phase that produced this error.
    pub fn phase(&self) -> ErrorPhase {
        self.phase
    }

    /// Reports whether this is a JSON input decoding error.
    pub fn is_input_error(&self) -> bool {
        self.phase == ErrorPhase::Input
    }

    /// Optional value at the error position (for example an argument type
    /// mismatch).
    pub fn index(&self) -> Option<u32> {
        self.index
    }

    /// Secondary offending value.
    pub fn value2(&self) -> Option<&ErrorValue> {
        self.extra().and_then(|e| e.value2.as_ref())
    }

    /// Expected array element type name (for `T0412`).
    pub fn type_name(&self) -> Option<&[u8]> {
        self.extra().and_then(|e| e.type_name.as_deref())
    }

    /// Function name associated with the error (for `D3140`).
    pub fn function_name(&self) -> Option<&[u8]> {
        self.extra().and_then(|e| e.function_name.as_deref())
    }

    /// Human-readable message.
    pub fn message(&self) -> String {
        if let Some(extra) = self.extra() {
            if let Some(message) = &extra.message {
                return message.clone();
            }
            if let Some(raw) = &extra.raw_message {
                return String::from_utf8_lossy(raw).into_owned();
            }
        }
        let template = message_template(self.code);
        if template.is_empty() {
            return self.code.as_str().to_string();
        }
        render_template(template, self)
    }

    /// Fills in the rendered message.
    pub(crate) fn finalize(mut self) -> Self {
        let missing = self
            .extra
            .as_ref()
            .is_none_or(|e| e.message.is_none() && e.raw_message.is_none());
        if missing && !message_template(self.code).is_empty() {
            let rendered = render_template(message_template(self.code), &self);
            self.extra_mut().message = Some(rendered);
        }
        self
    }

    /// Builds an error from a parser error.
    pub(crate) fn from_parser(err: jsonata_parser::Error) -> Self {
        let mut out = Error::compile(
            ErrorCode::parse(err.code.as_str()).unwrap_or(ErrorCode::S0500),
            err.position,
        );
        if let Some(token) = err.token {
            out.token = Some(convert_parser_value(token));
        }
        if let Some(value) = err.value {
            out.value = Some(convert_parser_value(value));
        }
        out
    }

    /// Builds an error from a value-layer error.
    pub(crate) fn from_value(err: jsonata_value::Error) -> Self {
        let code = ErrorCode::parse(err.code.as_str()).unwrap_or(ErrorCode::D2001);
        let mut out = Error::new(code);
        out.set_message_text(err.to_string());
        if (code == ErrorCode::D2001 || code == ErrorCode::U1003)
            && let Some(offset) = err.offset
        {
            out.position = Some(offset as u32);
        }
        if code == ErrorCode::D2001 || code == ErrorCode::U1003 {
            out.phase = ErrorPhase::Input;
        }
        out
    }

    /// Writes the extended fields used by the line protocol as `,"key":...`.
    pub fn write_line_fields(&self, out: &mut Vec<u8>) {
        use jsonata_value::encode_string;
        if let Some(pos) = self.position {
            out.extend_from_slice(b",\"position\":");
            out.extend_from_slice(pos.to_string().as_bytes());
        }
        if let Some(token) = &self.token {
            out.extend_from_slice(b",\"token\":");
            write_error_value(token, out);
        }
        if let Some(value) = &self.value {
            out.extend_from_slice(b",\"value\":");
            write_error_value(value, out);
        }
        if let Some(value2) = self.value2() {
            out.extend_from_slice(b",\"value2\":");
            write_error_value(value2, out);
        }
        if let Some(index) = self.index {
            out.extend_from_slice(b",\"index\":");
            out.extend_from_slice(index.to_string().as_bytes());
        }
        if let Some(name) = self.type_name() {
            out.extend_from_slice(b",\"type\":");
            encode_string(out, name);
        }
        if let Some(name) = self.function_name() {
            out.extend_from_slice(b",\"functionName\":");
            encode_string(out, name);
        }
    }
}

/// Internal boxed error used by the evaluator's hot paths.
#[derive(Debug)]
pub(crate) struct Fault(Box<Error>);

impl Fault {
    pub(crate) fn new(code: ErrorCode) -> Self {
        Fault(Box::new(Error::new(code)))
    }

    pub(crate) fn compile(code: ErrorCode, position: Option<u32>) -> Self {
        Fault(Box::new(Error::compile(code, position)))
    }

    pub(crate) fn from_parser(err: jsonata_parser::Error) -> Self {
        Fault(Box::new(Error::from_parser(err)))
    }

    pub(crate) fn from_value(err: jsonata_value::Error) -> Self {
        Fault(Box::new(Error::from_value(err)))
    }

    pub(crate) fn with_value(self, value: ErrorValue) -> Self {
        let mut inner = self.0;
        inner.value = Some(value);
        Fault(inner)
    }

    pub(crate) fn with_type(self, name: &str) -> Self {
        let mut inner = self.0;
        inner.set_type_name(name.as_bytes().to_vec());
        Fault(inner)
    }

    pub(crate) fn with_raw_message(self, message: Vec<u8>) -> Self {
        let mut inner = self.0;
        inner.set_raw_message(message);
        Fault(inner)
    }

    pub(crate) fn with_phase(self, phase: ErrorPhase) -> Self {
        let mut inner = self.0;
        inner.phase = phase;
        Fault(inner)
    }

    pub(crate) fn finalize(self) -> Self {
        Fault(Box::new(self.0.finalize()))
    }

    pub(crate) fn into_inner(self) -> Error {
        *self.0
    }
}

impl std::ops::Deref for Fault {
    type Target = Error;

    fn deref(&self) -> &Error {
        &self.0
    }
}

impl std::ops::DerefMut for Fault {
    fn deref_mut(&mut self) -> &mut Error {
        &mut self.0
    }
}

impl From<Error> for Fault {
    fn from(err: Error) -> Self {
        Fault(Box::new(err))
    }
}

fn convert_parser_value(v: jsonata_parser::ErrorValue) -> ErrorValue {
    match v {
        jsonata_parser::ErrorValue::String(bytes) => ErrorValue::String(bytes),
        jsonata_parser::ErrorValue::Number(n) => ErrorValue::Number(n),
        jsonata_parser::ErrorValue::Bool(b) => ErrorValue::Bool(b),
        jsonata_parser::ErrorValue::Null => ErrorValue::Null,
        jsonata_parser::ErrorValue::Regex => ErrorValue::Regex,
    }
}

/// Encodes one error value as compact JSON.
pub fn write_error_value(value: &ErrorValue, out: &mut Vec<u8>) {
    use jsonata_value::{Store, append_number, encode_string, from_f64};
    match value {
        ErrorValue::Null => out.extend_from_slice(b"null"),
        ErrorValue::Bool(true) => out.extend_from_slice(b"true"),
        ErrorValue::Bool(false) => out.extend_from_slice(b"false"),
        ErrorValue::Number(n) => {
            let store = Store::new(0);
            append_number(&store, from_f64(*n), out);
        }
        ErrorValue::String(bytes) => encode_string(out, bytes),
        ErrorValue::Json(bytes) => out.extend_from_slice(bytes),
        ErrorValue::Regex => out.extend_from_slice(b"{}"),
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())?;
        Ok(())
    }
}

impl std::error::Error for Error {}

/// Reference message template for a code, or empty when unknown.
pub(crate) fn message_template(code: ErrorCode) -> &'static str {
    match code {
        ErrorCode::S0101 => "String literal must be terminated by a matching quote",
        ErrorCode::S0102 => "Number out of range: {{token}}",
        ErrorCode::S0103 => "Unsupported escape sequence: \\{{token}}",
        ErrorCode::S0104 => "The escape sequence \\u must be followed by 4 hex digits",
        ErrorCode::S0105 => "Quoted property name must be terminated with a backquote (`)",
        ErrorCode::S0106 => "Comment has no closing tag",
        ErrorCode::S0107 => "Template string must be terminated with {{value}}",
        ErrorCode::S0108 => "A } in template string text must be escaped as \\}",
        ErrorCode::S0201 => "Syntax error: {{token}}",
        ErrorCode::S0202 => "Expected {{value}}, got {{token}}",
        ErrorCode::S0203 => "Expected {{value}} before end of expression",
        ErrorCode::S0204 => "Unknown operator: {{token}}",
        ErrorCode::S0205 => "Unexpected token: {{token}}",
        ErrorCode::S0206 => "Unknown expression type: {{token}}",
        ErrorCode::S0207 => "Unexpected end of expression",
        ErrorCode::S0208 => {
            "Parameter {{value}} of function definition must be a variable name (start with $)"
        }
        ErrorCode::S0209 => "A predicate cannot follow a grouping expression in a step",
        ErrorCode::S0210 => "Each step can only have one grouping expression",
        ErrorCode::S0211 => "The symbol {{token}} cannot be used as a unary operator",
        ErrorCode::S0212 => "The left side of := must be a variable name (start with $)",
        ErrorCode::S0213 => {
            "The literal value {{value}} cannot be used as a step within a path expression"
        }
        ErrorCode::S0214 => "The right side of {{token}} must be a variable name (start with $)",
        ErrorCode::S0215 => "A context variable binding must precede any predicates on a step",
        ErrorCode::S0216 => {
            "A context variable binding must precede the 'order-by' clause on a step"
        }
        ErrorCode::S0217 => {
            "The object representing the 'parent' cannot be derived from this expression"
        }
        ErrorCode::S0300 => "Invalid regular expression: {{value}}",
        ErrorCode::S0301 => "Empty regular expressions are not allowed",
        ErrorCode::S0302 => "No terminating / in regular expression",
        ErrorCode::S0401 => "Type parameters can only be applied to functions and arrays",
        ErrorCode::S0402 => "Choice groups containing parameterized types are not supported",
        ErrorCode::S0500 => "Attempted to evaluate an expression containing syntax error(s)",
        ErrorCode::T0410 => {
            "Argument {{index}} of function {{token}} does not match function signature"
        }
        ErrorCode::T0411 => {
            "Context value is not a compatible type with argument {{index}} of function {{token}}"
        }
        ErrorCode::T0412 => "Argument {{index}} of function {{token}} must be an array of {{type}}",
        ErrorCode::D1001 => "Number out of range: {{value}}",
        ErrorCode::D1002 => "Cannot negate a non-numeric value: {{value}}",
        ErrorCode::T1003 => "Key in object structure must evaluate to a string; got: {{value}}",
        ErrorCode::D1004 => "Regular expression matches zero length string",
        ErrorCode::T1005 => "Attempted to invoke a non-function. Did you mean ${{{token}}}?",
        ErrorCode::T1006 => "Attempted to invoke a non-function",
        ErrorCode::T1007 => {
            "Attempted to partially apply a non-function. Did you mean ${{{token}}}?"
        }
        ErrorCode::T1008 => "Attempted to partially apply a non-function",
        ErrorCode::D1009 => "Multiple key definitions evaluate to same key: {{value}}",
        ErrorCode::D1010 => "Attempted to access the Javascript object prototype",
        ErrorCode::T1010 => {
            "The matcher function argument passed to function {{token}} does not return the correct object structure"
        }
        ErrorCode::D1011 => {
            "Stack overflow. Check for non-terminating recursive function.  Consider rewriting as tail-recursive"
        }
        ErrorCode::D1012 => {
            "Evaluation timeout after {{value}} milliseconds. Check for infinite loop"
        }
        ErrorCode::D1013 => {
            "Object property names starting with _jsonata_ are reserved for internal use: {{value}}"
        }
        ErrorCode::D1014 => {
            "The location in a transform expression can only match objects in the copy that is being transformed"
        }
        ErrorCode::T2001 => "The left side of the {{token}} operator must evaluate to a number",
        ErrorCode::T2002 => "The right side of the {{token}} operator must evaluate to a number",
        ErrorCode::T2003 => "The left side of the range operator (..) must evaluate to an integer",
        ErrorCode::T2004 => "The right side of the range operator (..) must evaluate to an integer",
        ErrorCode::D2005 => "The left side of := must be a variable name (start with $)",
        ErrorCode::T2006 => {
            "The right side of the function application operator ~> must be a function"
        }
        ErrorCode::T2007 => {
            "Type mismatch when comparing values {{value}} and {{value2}} in order-by clause"
        }
        ErrorCode::T2008 => {
            "The expressions within an order-by clause must evaluate to numeric or string values"
        }
        ErrorCode::T2009 => {
            "The values {{value}} and {{value2}} either side of operator {{token}} must be of the same data type"
        }
        ErrorCode::T2010 => {
            "The expressions either side of operator {{token}} must evaluate to numeric or string values"
        }
        ErrorCode::T2011 => {
            "The insert/update clause of the transform expression must evaluate to an object: {{value}}"
        }
        ErrorCode::T2012 => {
            "The delete clause of the transform expression must evaluate to a string or array of strings: {{value}}"
        }
        ErrorCode::T2013 => {
            "The transform expression clones the input object using the $clone() function.  This has been overridden in the current scope by a non-function."
        }
        ErrorCode::D2014 => {
            "The size of the sequence allocated by the range operator (..) must not exceed 1e7.  Attempted to allocate {{value}}."
        }
        ErrorCode::D2015 => "The maximum sequence length of {{value}} was exceeded.",
        ErrorCode::D2016 => {
            "The size of the string requested by the $pad function must not exceed 1e7.  Attempted to allocate {{value}}."
        }
        ErrorCode::D3001 => "Attempting to invoke string function on Infinity or NaN",
        ErrorCode::D3010 => "Second argument of replace function cannot be an empty string",
        ErrorCode::D3011 => {
            "Fourth argument of replace function must evaluate to a positive number"
        }
        ErrorCode::D3012 => "Attempted to replace a matched string with a non-string value",
        ErrorCode::D3020 => "Third argument of split function must evaluate to a positive number",
        ErrorCode::D3030 => "Unable to cast value to a number: {{value}}",
        ErrorCode::D3040 => "Third argument of match function must evaluate to a positive number",
        ErrorCode::D3050 => {
            "The second argument of reduce function must be a function with at least two arguments"
        }
        ErrorCode::D3060 => "The sqrt function cannot be applied to a negative number: {{value}}",
        ErrorCode::D3061 => {
            "The power function has resulted in a value that cannot be represented as a JSON number: base={{value}}, exponent={{exp}}"
        }
        ErrorCode::D3070 => {
            "The single argument form of the sort function can only be applied to an array of strings or an array of numbers.  Use the second argument to specify a comparison function"
        }
        ErrorCode::D3080 => "The picture string must only contain a maximum of two sub-pictures",
        ErrorCode::D3081 => {
            "The sub-picture must not contain more than one instance of the 'decimal-separator' character"
        }
        ErrorCode::D3082 => {
            "The sub-picture must not contain more than one instance of the 'percent' character"
        }
        ErrorCode::D3083 => {
            "The sub-picture must not contain more than one instance of the 'per-mille' character"
        }
        ErrorCode::D3084 => {
            "The sub-picture must not contain both a 'percent' and a 'per-mille' character"
        }
        ErrorCode::D3085 => {
            "The mantissa part of a sub-picture must contain at least one character that is either an 'optional digit character' or a member of the 'decimal digit family'"
        }
        ErrorCode::D3086 => {
            "The sub-picture must not contain a passive character that is preceded by an active character and that is followed by another active character"
        }
        ErrorCode::D3087 => {
            "The sub-picture must not contain a 'grouping-separator' character that appears adjacent to a 'decimal-separator' character"
        }
        ErrorCode::D3088 => {
            "The sub-picture must not contain a 'grouping-separator' at the end of the integer part"
        }
        ErrorCode::D3089 => {
            "The sub-picture must not contain two adjacent instances of the 'grouping-separator' character"
        }
        ErrorCode::D3090 => {
            "The integer part of the sub-picture must not contain a member of the 'decimal digit family' that is followed by an instance of the 'optional digit character'"
        }
        ErrorCode::D3091 => {
            "The fractional part of the sub-picture must not contain an instance of the 'optional digit character' that is followed by a member of the 'decimal digit family'"
        }
        ErrorCode::D3092 => {
            "A sub-picture that contains a 'percent' or 'per-mille' character must not contain a character treated as an 'exponent-separator'"
        }
        ErrorCode::D3093 => {
            "The exponent part of the sub-picture must comprise only of one or more characters that are members of the 'decimal digit family'"
        }
        ErrorCode::D3100 => {
            "The radix of the formatBase function must be between 2 and 36.  It was given {{value}}"
        }
        ErrorCode::D3110 => {
            "The argument of the toMillis function must be an ISO 8601 formatted timestamp. Given {{value}}"
        }
        ErrorCode::D3120 => "Syntax error in expression passed to function eval: {{value}}",
        ErrorCode::D3121 => {
            "Dynamic error evaluating the expression passed to function eval: {{value}}"
        }
        ErrorCode::D3130 => {
            "Formatting or parsing an integer as a sequence starting with {{value}} is not supported by this implementation"
        }
        ErrorCode::D3131 => {
            "In a decimal digit pattern, all digits must be from the same decimal group"
        }
        ErrorCode::D3132 => "Unknown component specifier {{value}} in date/time picture string",
        ErrorCode::D3133 => {
            "The 'name' modifier can only be applied to months and days in the date/time picture string, not {{value}}"
        }
        ErrorCode::D3134 => {
            "The timezone integer format specifier cannot have more than four digits"
        }
        ErrorCode::D3135 => "No matching closing bracket ']' in date/time picture string",
        ErrorCode::D3136 => {
            "The date/time picture string is missing specifiers required to parse the timestamp"
        }
        ErrorCode::D3137 => "{{{message}}}",
        ErrorCode::D3138 => {
            "The $single() function expected exactly 1 matching result.  Instead it matched more."
        }
        ErrorCode::D3139 => {
            "The $single() function expected exactly 1 matching result.  Instead it matched 0."
        }
        ErrorCode::D3140 => "Malformed URL passed to ${{{functionName}}}(): {{value}}",
        ErrorCode::D3141 => "{{{message}}}",
        ErrorCode::D3142 => {
            "A width modifier in a date/time picture string cannot be greater than 100: {{value}}"
        }
        ErrorCode::U1002 => "memory limit exceeded",
        ErrorCode::U1003 => "Value or expression nested too deeply",
        ErrorCode::U1004 => "Regular expression is too expensive to evaluate",
        ErrorCode::U1005 => "Invalid use of the library",
        ErrorCode::D2001 => "Invalid JSON",
        _ => "",
    }
}

fn field_text(error: &Error, field: &str, raw: bool) -> String {
    use jsonata_value::encode_string;
    match field {
        "code" => error.code.as_str().to_string(),
        "message" => {
            if let Some(extra) = error.extra() {
                if let Some(raw) = &extra.raw_message {
                    String::from_utf8_lossy(raw).into_owned()
                } else if let Some(msg) = &extra.message {
                    msg.clone()
                } else {
                    String::new()
                }
            } else {
                String::new()
            }
        }
        "token" => match &error.token {
            Some(v) => {
                if raw {
                    match v {
                        ErrorValue::String(b) | ErrorValue::Json(b) => {
                            String::from_utf8_lossy(b).into_owned()
                        }
                        ErrorValue::Regex => "{}".to_string(),
                        other => other.to_string(),
                    }
                } else {
                    let mut out = Vec::new();
                    write_error_value(v, &mut out);
                    String::from_utf8_lossy(&out).into_owned()
                }
            }
            None => "undefined".to_string(),
        },
        "type" => match error.type_name() {
            Some(b) => {
                if raw {
                    String::from_utf8_lossy(b).into_owned()
                } else {
                    let mut out = Vec::new();
                    encode_string(&mut out, b);
                    String::from_utf8_lossy(&out).into_owned()
                }
            }
            None => "undefined".to_string(),
        },
        "functionName" => match error.function_name() {
            Some(b) => {
                if raw {
                    String::from_utf8_lossy(b).into_owned()
                } else {
                    let mut out = Vec::new();
                    encode_string(&mut out, b);
                    String::from_utf8_lossy(&out).into_owned()
                }
            }
            None => "undefined".to_string(),
        },
        "index" => error
            .index
            .map_or_else(|| "undefined".to_string(), |i| i.to_string()),
        "value" => value_field(error.value.as_ref(), raw),
        "value2" => value_field(error.value2(), raw),
        "exp" => "undefined".to_string(),
        _ => "undefined".to_string(),
    }
}

fn value_field(value: Option<&ErrorValue>, raw: bool) -> String {
    use jsonata_value::encode_string;
    match value {
        None => "undefined".to_string(),
        Some(ErrorValue::Regex) => "{}".to_string(),
        Some(v) => {
            if raw {
                match v {
                    ErrorValue::String(b) => String::from_utf8_lossy(b).into_owned(),
                    ErrorValue::Json(b) => String::from_utf8_lossy(b).into_owned(),
                    other => other.to_string(),
                }
            } else if let ErrorValue::String(b) = v {
                let mut out = Vec::new();
                encode_string(&mut out, b);
                String::from_utf8_lossy(&out).into_owned()
            } else {
                let mut out = Vec::new();
                write_error_value(v, &mut out);
                String::from_utf8_lossy(&out).into_owned()
            }
        }
    }
}

fn render_template(template: &str, error: &Error) -> String {
    let bytes = template.as_bytes();
    let mut out = String::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes.get(i) == Some(&b'{') && bytes.get(i + 1) == Some(&b'{') {
            let triple = bytes.get(i + 2) == Some(&b'{');
            let open = if triple { 3 } else { 2 };
            let close = if triple { "}}}" } else { "}}" };
            if let Some(rel) = template.get(i + open..).and_then(|s| s.find(close)) {
                let end = i + open + rel;
                let field = template.get(i + open..end).unwrap_or("");
                out.push_str(&field_text(error, field, triple));
                i = end + close.len();
                continue;
            }
        }
        let ch = template
            .get(i..)
            .and_then(|s| s.chars().next())
            .unwrap_or('\u{fffd}');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
