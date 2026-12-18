//! `cfg!` evaluation for the three desktop targets Superba supports.
//!
//! Only the predicates the feature registry uses are understood; anything else is
//! an error so the generator is extended instead of guessing.

use anyhow::{Result, bail};
use superba_catalog::Os;
use syn::{Expr, Lit, Meta, punctuated::Punctuated, token::Comma};

/// A value that may differ per platform.
#[derive(Clone, Debug, PartialEq)]
pub enum PerOs<T> {
    Uniform(T),
    ByOs { macos: T, linux: T, windows: T },
}

impl<T: Clone + PartialEq> PerOs<T> {
    pub fn from_fn(mut f: impl FnMut(Os) -> Result<T>) -> Result<Self> {
        let macos = f(Os::Macos)?;
        let linux = f(Os::Linux)?;
        let windows = f(Os::Windows)?;
        if macos == linux && linux == windows {
            Ok(PerOs::Uniform(macos))
        } else {
            Ok(PerOs::ByOs {
                macos,
                linux,
                windows,
            })
        }
    }

    pub fn get(&self, os: Os) -> &T {
        match self {
            PerOs::Uniform(v) => v,
            PerOs::ByOs {
                macos,
                linux,
                windows,
            } => match os {
                Os::Macos => macos,
                Os::Linux => linux,
                Os::Windows => windows,
            },
        }
    }
}

/// Evaluate the predicate inside `cfg!(...)` for a release build on `os`.
pub fn eval_cfg_meta(meta: &Meta, os: Os) -> Result<bool> {
    match meta {
        Meta::Path(p) => {
            let id = p.get_ident().map(|i| i.to_string()).unwrap_or_default();
            Ok(match id.as_str() {
                "windows" => os == Os::Windows,
                "unix" => os != Os::Windows,
                // Release builds (what users run) have no debug assertions / tests.
                "debug_assertions" | "test" => false,
                other => bail!("unsupported cfg flag `{other}`"),
            })
        }
        Meta::NameValue(nv) => {
            let name = nv
                .path
                .get_ident()
                .map(|i| i.to_string())
                .unwrap_or_default();
            let Expr::Lit(lit) = &nv.value else {
                bail!("unsupported cfg value for `{name}`");
            };
            let Lit::Str(s) = &lit.lit else {
                bail!("unsupported cfg literal for `{name}`");
            };
            let v = s.value();
            Ok(match name.as_str() {
                "target_os" => v == os.as_str(),
                "target_family" => match v.as_str() {
                    "unix" => os != Os::Windows,
                    "windows" => os == Os::Windows,
                    _ => false,
                },
                "target_vendor" => v == "apple" && os == Os::Macos,
                // `feature = ".."`: features of the codex crates are not known here;
                // fail loudly so the generator is extended instead of guessing.
                other => bail!("unsupported cfg key `{other}`"),
            })
        }
        Meta::List(list) => {
            let name = list
                .path
                .get_ident()
                .map(|i| i.to_string())
                .unwrap_or_default();
            let args: Punctuated<Meta, Comma> =
                list.parse_args_with(Punctuated::parse_terminated)?;
            match name.as_str() {
                "any" => {
                    for a in &args {
                        if eval_cfg_meta(a, os)? {
                            return Ok(true);
                        }
                    }
                    Ok(false)
                }
                "all" => {
                    for a in &args {
                        if !eval_cfg_meta(a, os)? {
                            return Ok(false);
                        }
                    }
                    Ok(true)
                }
                "not" => {
                    if args.len() != 1 {
                        bail!("cfg not() takes one predicate");
                    }
                    Ok(!eval_cfg_meta(&args[0], os)?)
                }
                other => bail!("unsupported cfg combinator `{other}`"),
            }
        }
    }
}

/// Build-time environment variables that openai/codex's release workflows set to
/// a real secret (`rust-release.yml` and `rust-release-windows.yml` pass a
/// repository variable; CI passes a fixture). An official release build always
/// has a value, and it is never one of the literals the source compares it with.
const RELEASE_SECRET_ENV: &[&str] = &["CODEX_BUNDLED_STATSIG_CLIENT_KEY"];

/// Evaluate a boolean const expression: `true`, `cfg!(..)`, `!e`, `a && b`, `a || b`,
/// `(e)`, `if c { a } else { b }`, and for an official release build
/// `match option_env!("NAME") { Some(v) => e, None => e }` over a
/// [`RELEASE_SECRET_ENV`] variable, with `matches!(v.as_bytes(), b"…" | …)` (or
/// `matches!(v, "…" | …)`) false inside the `Some` arm.
pub fn eval_bool_expr(expr: &Expr, os: Os) -> Result<bool> {
    eval_with(expr, os, &[])
}

/// [`eval_bool_expr`] with the names bound to a release secret by enclosing
/// `match option_env!(..)` arms.
fn eval_with(expr: &Expr, os: Os, secrets: &[String]) -> Result<bool> {
    let eval_bool_expr = |e: &Expr, os: Os| eval_with(e, os, secrets);
    match expr {
        Expr::Lit(l) => match &l.lit {
            Lit::Bool(b) => Ok(b.value),
            _ => bail!("non-bool literal"),
        },
        Expr::Macro(m) if m.mac.path.is_ident("cfg") => {
            let meta: Meta = m.mac.parse_body()?;
            eval_cfg_meta(&meta, os)
        }
        Expr::Macro(m) if m.mac.path.is_ident("matches") => eval_secret_matches(&m.mac, secrets),
        Expr::Match(m) => eval_option_env_match(m, os, secrets),
        Expr::Unary(u) if matches!(u.op, syn::UnOp::Not(_)) => Ok(!eval_bool_expr(&u.expr, os)?),
        Expr::Binary(b) => match b.op {
            syn::BinOp::And(_) => Ok(eval_bool_expr(&b.left, os)? && eval_bool_expr(&b.right, os)?),
            syn::BinOp::Or(_) => Ok(eval_bool_expr(&b.left, os)? || eval_bool_expr(&b.right, os)?),
            _ => bail!("unsupported binary operator"),
        },
        Expr::Paren(p) => eval_bool_expr(&p.expr, os),
        Expr::Group(g) => eval_bool_expr(&g.expr, os),
        Expr::If(i) => {
            let cond = eval_bool_expr(&i.cond, os)?;
            let branch = if cond {
                block_tail(&i.then_branch)?
            } else {
                match &i.else_branch {
                    Some((_, e)) => else_tail(e)?,
                    None => bail!("if without else"),
                }
            };
            eval_bool_expr(branch, os)
        }
        other => bail!("unsupported bool expression `{}`", quote::quote!(#other)),
    }
}

/// `match option_env!("NAME") { Some(v) => a, None => b }` for a
/// [`RELEASE_SECRET_ENV`] variable: an official release build has it, so `a`,
/// with `v` bound to the secret. Any other `match` is an error.
fn eval_option_env_match(m: &syn::ExprMatch, os: Os, secrets: &[String]) -> Result<bool> {
    let Expr::Macro(scrutinee) = &*m.expr else {
        bail!("unsupported match scrutinee");
    };
    if !scrutinee.mac.path.is_ident("option_env") {
        bail!("unsupported match scrutinee");
    }
    let name: syn::LitStr = scrutinee.mac.parse_body()?;
    let name = name.value();
    if !RELEASE_SECRET_ENV.contains(&name.as_str()) {
        bail!("unsupported build-time variable `{name}`: not known to be set in release builds");
    }
    let mut some = None;
    let mut none = false;
    for arm in &m.arms {
        if arm.guard.is_some() {
            bail!("unsupported match guard on option_env!(\"{name}\")");
        }
        match &arm.pat {
            syn::Pat::TupleStruct(t) if t.path.is_ident("Some") && t.elems.len() == 1 => {
                let binding = match &t.elems[0] {
                    syn::Pat::Ident(i) if i.by_ref.is_none() && i.subpat.is_none() => {
                        Some(i.ident.to_string())
                    }
                    syn::Pat::Wild(_) => None,
                    _ => bail!("unsupported Some(..) pattern on option_env!(\"{name}\")"),
                };
                if some.replace((binding, &*arm.body)).is_some() {
                    bail!("two Some arms on option_env!(\"{name}\")");
                }
            }
            syn::Pat::Ident(i) if i.ident == "None" && i.subpat.is_none() => none = true,
            syn::Pat::Path(p) if p.path.is_ident("None") => none = true,
            _ => bail!("unsupported pattern on option_env!(\"{name}\")"),
        }
    }
    let (Some((binding, body)), true) = (some, none) else {
        bail!("option_env!(\"{name}\") must be matched with exactly Some(..) and None");
    };
    let mut inner = secrets.to_vec();
    inner.extend(binding);
    eval_with(body, os, &inner)
}

/// `matches!(v.as_bytes(), b"…" | b"…")` or `matches!(v, "…" | "…")` where `v` is
/// bound to a release secret: false, because a secret is none of the literals.
fn eval_secret_matches(mac: &syn::Macro, secrets: &[String]) -> Result<bool> {
    let (scrutinee, pat) = mac.parse_body_with(|input: syn::parse::ParseStream<'_>| {
        let e: Expr = input.parse()?;
        input.parse::<syn::Token![,]>()?;
        let p = syn::Pat::parse_multi_with_leading_vert(input)?;
        Ok((e, p))
    })?;
    let (ident, bytes) = match &scrutinee {
        Expr::Path(p) => (p.path.get_ident(), false),
        Expr::MethodCall(c) if c.method == "as_bytes" && c.args.is_empty() => match &*c.receiver {
            Expr::Path(p) => (p.path.get_ident(), true),
            _ => (None, true),
        },
        _ => (None, false),
    };
    let Some(ident) = ident.filter(|i| secrets.iter().any(|s| *i == s)) else {
        bail!("unsupported matches! scrutinee");
    };
    let lits: Vec<&syn::Pat> = match &pat {
        syn::Pat::Or(o) => o.cases.iter().collect(),
        other => vec![other],
    };
    for case in lits {
        let ok = match case {
            syn::Pat::Lit(l) => match &l.lit {
                Lit::ByteStr(_) => bytes,
                Lit::Str(_) => !bytes,
                _ => false,
            },
            _ => false,
        };
        if !ok {
            bail!("unsupported matches! pattern on the release secret `{ident}`");
        }
    }
    Ok(false)
}

/// The trailing expression of a `{ expr }` block.
pub fn block_tail(b: &syn::Block) -> Result<&Expr> {
    match b.stmts.as_slice() {
        [syn::Stmt::Expr(e, None)] => Ok(e),
        _ => bail!("expected a block with a single tail expression"),
    }
}

/// The expression of an `else` branch (`else { e }` or `else if ..`).
pub fn else_tail(e: &Expr) -> Result<&Expr> {
    match e {
        Expr::Block(b) => block_tail(&b.block),
        Expr::If(_) => Ok(e),
        _ => bail!("unsupported else branch"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(src: &str, os: Os) -> Result<bool> {
        eval_bool_expr(&syn::parse_str::<Expr>(src)?, os)
    }

    #[test]
    fn cfg_predicates_per_os() {
        assert!(eval("cfg!(windows)", Os::Windows).unwrap());
        assert!(!eval("cfg!(windows)", Os::Linux).unwrap());
        assert!(eval("cfg!(unix)", Os::Macos).unwrap());
        assert!(eval(r#"cfg!(target_os = "macos")"#, Os::Macos).unwrap());
        assert!(!eval(r#"cfg!(target_os = "macos")"#, Os::Linux).unwrap());
        assert!(
            eval(
                r#"cfg!(any(target_os = "macos", target_os = "linux", target_os = "windows"))"#,
                Os::Windows
            )
            .unwrap()
        );
        assert!(eval(r#"cfg!(all(unix, not(target_os = "macos")))"#, Os::Linux).unwrap());
        assert!(!eval(r#"cfg!(all(unix, not(target_os = "macos")))"#, Os::Macos).unwrap());
        assert!(eval("!cfg!(windows) && true", Os::Linux).unwrap());
        assert!(eval("if cfg!(windows) { false } else { true }", Os::Linux).unwrap());
        assert!(!eval("cfg!(debug_assertions)", Os::Linux).unwrap());
    }

    #[test]
    fn release_secrets_are_set_and_never_a_source_literal() {
        // openai/codex rust-v0.180.0-alpha.5, features/src/lib.rs (statsig_gates).
        let src = r#"match option_env!("CODEX_BUNDLED_STATSIG_CLIENT_KEY") {
            Some(key) => !matches!(key.as_bytes(), b"" | b"client-launch-fixture"),
            None => false,
        }"#;
        for os in [Os::Macos, Os::Linux, Os::Windows] {
            assert!(eval(src, os).unwrap());
        }
        let src = r#"match option_env!("CODEX_BUNDLED_STATSIG_CLIENT_KEY") {
            Some(k) => matches!(k, "x"),
            None => true,
        }"#;
        assert!(!eval(src, Os::Linux).unwrap());
        let src = r#"match option_env!("CODEX_BUNDLED_STATSIG_CLIENT_KEY") {
            Some(_) => cfg!(windows),
            None => true,
        }"#;
        assert!(eval(src, Os::Windows).unwrap());
        assert!(!eval(src, Os::Linux).unwrap());
    }

    #[test]
    fn other_build_time_values_fail_loudly() {
        // A variable not known to be set in release builds.
        assert!(
            eval(
                r#"match option_env!("CODEX_OTHER") { Some(_) => true, None => false }"#,
                Os::Linux
            )
            .is_err()
        );
        // Missing None arm, a guard, or a non-literal pattern.
        assert!(
            eval(
                r#"match option_env!("CODEX_BUNDLED_STATSIG_CLIENT_KEY") { Some(_) => true, _ => false }"#,
                Os::Linux
            )
            .is_err()
        );
        assert!(
            eval(
                r#"match option_env!("CODEX_BUNDLED_STATSIG_CLIENT_KEY") { Some(k) if true => true, None => false }"#,
                Os::Linux
            )
            .is_err()
        );
        assert!(
            eval(
                r#"match option_env!("CODEX_BUNDLED_STATSIG_CLIENT_KEY") { Some(k) => matches!(k.as_bytes(), [b'a', ..]), None => false }"#,
                Os::Linux
            )
            .is_err()
        );
        // Byte literals against a str, and matches! on something unbound.
        assert!(
            eval(
                r#"match option_env!("CODEX_BUNDLED_STATSIG_CLIENT_KEY") { Some(k) => matches!(k, b""), None => false }"#,
                Os::Linux
            )
            .is_err()
        );
        assert!(eval(r#"matches!(key.as_bytes(), b"")"#, Os::Linux).is_err());
        assert!(eval(r#"match x { _ => true }"#, Os::Linux).is_err());
    }

    #[test]
    fn unknown_predicates_fail_loudly() {
        assert!(eval(r#"cfg!(feature = "x")"#, Os::Linux).is_err());
        assert!(eval("cfg!(target_pointer_width_is_weird)", Os::Linux).is_err());
        assert!(eval("some_fn()", Os::Linux).is_err());
        assert!(eval("1 + 1", Os::Linux).is_err());
    }
}
