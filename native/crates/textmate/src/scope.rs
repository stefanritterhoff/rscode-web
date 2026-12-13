//! A scope path and the token type vscode-textmate's `AttributedScopeStack` carries next to it. Plain Rust: the
//! theme resolves a scope stack against its rules with no regex engine, so this module and `theme` build for wasm32
//! while the grammar side does not.

use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StandardTokenType {
    Other,
    Comment,
    String,
    RegEx,
}

/// A scope path, innermost last, with the attributes vscode-textmate encodes next to it: the
/// embedded language and standard token type of the innermost scope that sets them.
pub struct ScopeStack {
    pub parent: Option<Rc<ScopeStack>>,
    pub scope_name: String,
    pub language: Option<Rc<str>>,
    pub token_type: Option<StandardTokenType>,
}

impl ScopeStack {
    /// `AttributedScopeStack.equals`: the same scope names and attributes down the stack.
    pub fn equals(a: &Rc<ScopeStack>, b: &Rc<ScopeStack>) -> bool {
        let (mut a, mut b) = (Some(a), Some(b));
        loop {
            match (a, b) {
                (Some(x), Some(y)) if Rc::ptr_eq(x, y) => return true,
                (Some(x), Some(y)) if x.scope_name == y.scope_name && x.language == y.language && x.token_type == y.token_type => (a, b) = (x.parent.as_ref(), y.parent.as_ref()),
                (None, None) => return true,
                _ => return false,
            }
        }
    }

    pub fn from_names(names: &[&str]) -> Rc<ScopeStack> {
        let mut stack: Option<Rc<ScopeStack>> = None;
        for name in names {
            stack = Some(Rc::new(ScopeStack { parent: stack, scope_name: name.to_string(), language: None, token_type: None }));
        }
        stack.expect("at least one scope")
    }

    /// Root first.
    pub fn names(&self) -> Vec<&str> {
        let mut names = vec![self.scope_name.as_str()];
        let mut current = self.parent.as_deref();
        while let Some(stack) = current {
            names.push(&stack.scope_name);
            current = stack.parent.as_deref();
        }
        names.reverse();
        names
    }
}
