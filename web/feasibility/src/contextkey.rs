//! Context keys and `when` clauses: `platform/contextkey/common/scanner.ts` and `contextkey.ts`, as
//! `native/crates/app/src/contextkey.rs` ports them, cut down to the operators the port's own menus
//! name.
//!
//! A [`Context`] is a lookup of key to value, where a key that was never set is JavaScript's
//! `undefined`; an [`Expr`] is a parsed `when` clause and [`Expr::evaluate`] is `contextKeyService`
//! answering `true` or `false` for it. Values follow JavaScript's rules rather than Rust's: an empty
//! string, `0` and a missing key are all false, which is why `activeEditor || foldersViewVisible &&
//! sideBarFocus` reads the way it does - `activeEditor` is a *string* upstream (the editor's pane id)
//! and its truthiness is "an editor is open".
//!
//! What this slice leaves out, and why, is at [`Expr::deserialize`]: the regex operator `=~`, the
//! numeric comparisons and `in`/`not in` need a regex engine or an array value and no row of the
//! port's menus names one.

use std::collections::HashMap;

use crate::json::Value;

/// A lookup of context key values (`IContext`); `None` is JavaScript's `undefined`.
pub(crate) trait Context {
    fn value(&self, key: &str) -> Option<&Value>;
}

impl Context for HashMap<String, Value> {
    fn value(&self, key: &str) -> Option<&Value> {
        self.get(key)
    }
}

/// `CONSTANT_VALUES` for the build the page is: `isWeb` holds, every other platform key does not.
/// A constant name is not a context key, so `isWeb` in a `when` never reaches the map.
fn constant(key: &str) -> Option<bool> {
    match key {
        "true" => Some(true),
        "false" | "isMac" | "isMacNative" | "isWindows" | "isLinux" | "isChromeOS" | "isEdge" | "isFirefox" | "isChrome" | "isSafari" => Some(false),
        "isWeb" => Some(true),
        _ => None,
    }
}

/// `ContextKeyExpression`; the variants are the `ContextKeyExprType`s the menus use.
#[derive(Clone, Debug)]
pub(crate) enum Expr {
    False,
    True,
    Defined(String),
    Not(String),
    Equals(String, Value),
    NotEquals(String, Value),
    And(Vec<Expr>),
    Or(Vec<Expr>),
}

impl Expr {
    pub(crate) fn boolean(value: bool) -> Expr {
        if value { Expr::True } else { Expr::False }
    }

    /// `ContextKeyExpr.has(key)`, which folds a constant name to a literal.
    pub(crate) fn has(key: &str) -> Expr {
        match constant(key) {
            Some(value) => Expr::boolean(value),
            None => Expr::Defined(key.into()),
        }
    }

    /// `ContextKeyExpr.not(key)`.
    pub(crate) fn not(key: &str) -> Expr {
        match constant(key) {
            Some(value) => Expr::boolean(!value),
            None => Expr::Not(key.into()),
        }
    }

    /// `ContextKeyExpr.equals(key, value)`; a boolean folds to `has` or `not`, as upstream does.
    pub(crate) fn key_equals(key: &str, value: Value) -> Expr {
        if let Value::Bool(value) = value {
            // `key == true` is `has(key)`, and `key == false` is `not(key)`.
            return if value { Expr::has(key) } else { Expr::not(key) };
        }
        match constant(key) {
            Some(constant) => Expr::boolean(value == Value::String(constant.to_string())),
            None => Expr::Equals(key.into(), value),
        }
    }

    /// `ContextKeyExpr.and`: `None` when no term is left, which is a `when` that always holds.
    pub(crate) fn and(terms: Vec<Option<Expr>>) -> Option<Expr> {
        let mut terms: Vec<Expr> = terms.into_iter().flatten().filter(|term| !matches!(term, Expr::True)).collect();
        if terms.iter().any(|term| matches!(term, Expr::False)) {
            return Some(Expr::False);
        }
        match terms.len() {
            0 => None,
            1 => terms.pop(),
            _ => Some(Expr::And(terms)),
        }
    }

    /// `ContextKeyExpr.or`.
    pub(crate) fn or(terms: Vec<Option<Expr>>) -> Option<Expr> {
        let mut terms: Vec<Expr> = terms.into_iter().flatten().filter(|term| !matches!(term, Expr::False)).collect();
        if terms.iter().any(|term| matches!(term, Expr::True)) {
            return Some(Expr::True);
        }
        match terms.len() {
            0 => None,
            1 => terms.pop(),
            _ => Some(Expr::Or(terms)),
        }
    }

    /// The negation, without upstream's cached `negated` pointer: the menus negate a row's `when`
    /// once at build time, not per evaluation.
    pub(crate) fn negate(&self) -> Expr {
        match self {
            Expr::False => Expr::True,
            Expr::True => Expr::False,
            Expr::Defined(key) => Expr::Not(key.clone()),
            Expr::Not(key) => Expr::Defined(key.clone()),
            Expr::Equals(key, value) => Expr::NotEquals(key.clone(), value.clone()),
            Expr::NotEquals(key, value) => Expr::Equals(key.clone(), value.clone()),
            Expr::And(terms) => Expr::Or(terms.iter().map(Expr::negate).collect()),
            Expr::Or(terms) => Expr::And(terms.iter().map(Expr::negate).collect()),
        }
    }

    /// `Parser.parse`: `input` to an expression, or `None` when it does not parse. Left out with the
    /// operators that need them: `/regex/` literals (`=~`), `<` `<=` `>` `>=`, `in` and `not in`, and
    /// the array literals `in` reads. Every `when` the port's registrations name is in the subset
    /// below, and a `when` that failed to parse would be a menu item that never shows, so the rows
    /// are covered by a check in `menus.rs`.
    pub(crate) fn deserialize(input: &str) -> Option<Expr> {
        let tokens = tokenize(input)?;
        let mut parser = Parser { tokens, at: 0 };
        let expression = parser.parse_or()?;
        (parser.at == parser.tokens.len()).then_some(expression)
    }

    /// `ContextKeyExpr.evaluate`.
    pub(crate) fn evaluate(&self, context: &dyn Context) -> bool {
        match self {
            Expr::False => false,
            Expr::True => true,
            Expr::Defined(key) => truthy(context.value(key)),
            Expr::Not(key) => !truthy(context.value(key)),
            Expr::Equals(key, value) => loose_equals(context.value(key), value),
            Expr::NotEquals(key, value) => !loose_equals(context.value(key), value),
            Expr::And(terms) => terms.iter().all(|term| term.evaluate(context)),
            Expr::Or(terms) => terms.iter().any(|term| term.evaluate(context)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Not,
    And,
    Or,
    Equals,
    NotEquals,
    Open,
    Close,
    Ident(String),
    Text(String),
}

/// `Scanner`: the token stream of a `when` clause.
fn tokenize(input: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let character = chars[at];
        let next = chars.get(at + 1).copied();
        match character {
            character if character.is_whitespace() => at += 1,
            '!' if next == Some('=') => {
                tokens.push(Token::NotEquals);
                at += 2;
            }
            '!' => {
                tokens.push(Token::Not);
                at += 1;
            }
            '&' if next == Some('&') => {
                tokens.push(Token::And);
                at += 2;
            }
            '|' if next == Some('|') => {
                tokens.push(Token::Or);
                at += 2;
            }
            '=' if next == Some('=') => {
                tokens.push(Token::Equals);
                at += 2;
            }
            '(' => {
                tokens.push(Token::Open);
                at += 1;
            }
            ')' => {
                tokens.push(Token::Close);
                at += 1;
            }
            '\'' => {
                let mut text = String::new();
                at += 1;
                loop {
                    match chars.get(at) {
                        // A backslash escapes the character after it, which is how the scanner reads
                        // the escaped quote.
                        Some('\\') => {
                            text.push(*chars.get(at + 1)?);
                            at += 2;
                        }
                        Some('\'') => {
                            at += 1;
                            break;
                        }
                        Some(character) => {
                            text.push(*character);
                            at += 1;
                        }
                        None => return None,
                    }
                }
                tokens.push(Token::Text(text));
            }
            character if character.is_alphabetic() || character == '_' || character == '$' => {
                let mut ident = String::new();
                while let Some(character) = chars.get(at).filter(|character| character.is_alphanumeric() || **character == '.' || **character == '_' || **character == '$') {
                    ident.push(*character);
                    at += 1;
                }
                tokens.push(Token::Ident(ident));
            }
            // `/` (a regex literal), `<` and `>` (comparisons), `,` and `[` (arrays): left out above.
            _ => return None,
        }
    }
    Some(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn take(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        if token.is_some() {
            self.at += 1;
        }
        token
    }

    /// `or_expr`: `and ( '||' and )*`.
    fn parse_or(&mut self) -> Option<Expr> {
        let mut terms = vec![Some(self.parse_and()?)];
        while self.peek() == Some(&Token::Or) {
            self.take();
            terms.push(Some(self.parse_and()?));
        }
        Expr::or(terms).or(Some(Expr::False))
    }

    /// `and_expr`: `unary ( '&&' unary )*`.
    fn parse_and(&mut self) -> Option<Expr> {
        let mut terms = vec![Some(self.parse_unary()?)];
        while self.peek() == Some(&Token::And) {
            self.take();
            terms.push(Some(self.parse_unary()?));
        }
        Expr::and(terms).or(Some(Expr::True))
    }

    /// `unary_expr`: `'!' unary | paren_expr`.
    fn parse_unary(&mut self) -> Option<Expr> {
        if self.peek() == Some(&Token::Not) {
            self.take();
            return Some(self.parse_unary()?.negate());
        }
        self.parse_atom()
    }

    /// `paren_expr`: a parenthesised `or`, `key == 'value'`, or a bare key.
    fn parse_atom(&mut self) -> Option<Expr> {
        match self.take()? {
            Token::Open => {
                let expression = self.parse_or()?;
                (self.take()? == Token::Close).then_some(expression)
            }
            Token::Ident(key) if matches!(self.peek(), Some(Token::Equals | Token::NotEquals)) => {
                let negated = self.take()? == Token::NotEquals;
                let Token::Text(value) = self.take()? else { return None };
                let equals = Expr::key_equals(&key, Value::String(value));
                Some(if negated { equals.negate() } else { equals })
            }
            Token::Ident(key) => Some(Expr::has(&key)),
            _ => None,
        }
    }
}

/// JavaScript truthiness of a context value; `None` is `undefined`.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => *number != 0.0 && !number.is_nan(),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// JavaScript's `==` against a string, which is the only right-hand side these rows use: an
/// undefined key never equals a string.
fn loose_equals(value: Option<&Value>, other: &Value) -> bool {
    match value {
        None => false,
        Some(value) => match (value, other) {
            (Value::Number(left), Value::String(right)) => right.parse::<f64>().is_ok_and(|right| *left == right),
            (left, right) => left == right,
        },
    }
}

/// Builds the context a surface's rows are evaluated against. One insertion per key the rows name,
/// so the map is a dozen entries, not the native port's hundred: a key the port does not set is
/// `undefined` here exactly as it would be upstream where nothing sets it.
pub(crate) type Values = HashMap<String, Value>;

#[cfg(test)]
mod tests {
    use super::*;

    fn context(pairs: &[(&str, Value)]) -> Values {
        pairs.iter().map(|(key, value)| ((*key).to_string(), value.clone())).collect()
    }

    #[test]
    fn a_bare_key_is_its_truthiness() {
        let set = context(&[("editorFocus", Value::Bool(true)), ("activeEditor", Value::String(String::new()))]);
        assert!(Expr::deserialize("editorFocus").expect("parses").evaluate(&set));
        assert!(!Expr::deserialize("activeEditor").expect("parses").evaluate(&set));
        assert!(Expr::deserialize("!activeEditor").expect("parses").evaluate(&set));
        assert!(!Expr::deserialize("editorHasSelection").expect("parses").evaluate(&set));
    }

    #[test]
    fn and_binds_tighter_than_or() {
        // `activeEditor || foldersViewVisible && sideBarFocus` is an or of a key and an and.
        let none = context(&[]);
        let sidebar = context(&[("foldersViewVisible", Value::Bool(true)), ("sideBarFocus", Value::Bool(true))]);
        let expression = Expr::deserialize("activeEditor || foldersViewVisible && sideBarFocus").expect("parses");
        assert!(!expression.evaluate(&none));
        assert!(expression.evaluate(&sidebar));
    }

    #[test]
    fn a_comparison_and_its_negation() {
        let context = context(&[("resourceScheme", Value::String("file".into()))]);
        assert!(Expr::deserialize("resourceScheme == 'file'").expect("parses").evaluate(&context));
        assert!(!Expr::deserialize("resourceScheme != 'file'").expect("parses").evaluate(&context));
        assert!(Expr::deserialize("!(resourceScheme == 'file')").expect("parses").negate().evaluate(&context));
        // A key nothing set is `undefined`, which equals no string.
        assert!(!Expr::deserialize("resourceScheme == 'untitled'").expect("parses").evaluate(&context));
    }

    #[test]
    fn constants_are_not_context_keys() {
        let none = context(&[]);
        assert!(Expr::deserialize("isWeb").expect("parses").evaluate(&none));
        assert!(!Expr::deserialize("isMacNative").expect("parses").evaluate(&none));
        assert!(Expr::deserialize("!isMacNative").expect("parses").evaluate(&none));
    }

    #[test]
    fn the_operators_left_out_do_not_parse() {
        assert!(Expr::deserialize("resourceExtname =~ /^\\.rs$/").is_none());
        assert!(Expr::deserialize("editorGroupCount > 1").is_none());
        assert!(Expr::deserialize("editorFocus &&").is_none());
    }
}
