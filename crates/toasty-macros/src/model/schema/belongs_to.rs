use super::ForeignKeyField;

#[derive(Debug)]
pub(crate) struct BelongsTo {
    /// Target type
    pub(crate) ty: syn::Type,

    /// Foreign key
    pub(crate) foreign_key: Vec<ForeignKeyField>,

    /// Database constraint requested with `foreign_key(...)`.
    pub(crate) constraint: FkConstraint,
}

/// The `foreign_key(...)` option of `#[belongs_to]`.
#[derive(Debug)]
pub(crate) struct FkConstraint {
    /// `None` for `foreign_key(disabled)`.
    pub(crate) actions: Option<FkActions>,

    /// The `foreign_key` path, when the option was written explicitly.
    pub(crate) attr: Option<syn::Path>,
}

#[derive(Debug, Default)]
pub(crate) struct FkActions {
    pub(crate) on_delete: FkAction,
    pub(crate) on_update: FkAction,
}

/// One referential action, with the identifier it was parsed from (for
/// error spans). `ident` is `None` for the implicit `restrict` default.
#[derive(Debug, Default)]
pub(crate) struct FkAction {
    pub(crate) kind: ReferentialAction,
    pub(crate) ident: Option<syn::Ident>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReferentialAction {
    #[default]
    Restrict,
    Cascade,
    SetNull,
    SetDefault,
    NoAction,
}

impl ReferentialAction {
    /// The variant name of `toasty_core::schema::db::ReferentialAction`.
    pub(crate) fn variant(self) -> &'static str {
        match self {
            Self::Restrict => "Restrict",
            Self::Cascade => "Cascade",
            Self::SetNull => "SetNull",
            Self::SetDefault => "SetDefault",
            Self::NoAction => "NoAction",
        }
    }
}

impl FkActions {
    /// The actions with their option name (`on_delete` / `on_update`), for
    /// validation messages.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&'static str, &FkAction)> {
        [
            ("on_delete", &self.on_delete),
            ("on_update", &self.on_update),
        ]
        .into_iter()
    }
}

impl BelongsTo {
    pub(super) fn from_ast(
        attr: &syn::Attribute,
        field_name: &syn::Ident,
        ty: &syn::Type,
        names: &[syn::Ident],
    ) -> syn::Result<Self> {
        let mut fk_sources: Option<Vec<syn::Ident>> = None;
        let mut fk_targets: Option<Vec<syn::Ident>> = None;
        let mut constraint = FkConstraint {
            actions: Some(FkActions::default()),
            attr: None,
        };

        // `#[belongs_to]` with no arguments infers both `key` and `references`;
        // only parse nested meta when arguments are actually present.
        if !matches!(attr.meta, syn::Meta::Path(_)) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("key") {
                    if fk_sources.is_some() {
                        return Err(meta.error(
                            "`key` specified more than once; use `key = [a, b]` for composite foreign keys",
                        ));
                    }
                    fk_sources = Some(parse_idents(&meta)?);
                    Ok(())
                } else if meta.path.is_ident("references") {
                    if fk_targets.is_some() {
                        return Err(meta.error(
                            "`references` specified more than once; use `references = [a, b]` for composite foreign keys",
                        ));
                    }
                    fk_targets = Some(parse_idents(&meta)?);
                    Ok(())
                } else if meta.path.is_ident("foreign_key") {
                    if constraint.attr.is_some() {
                        return Err(meta.error("`foreign_key` specified more than once"));
                    }
                    constraint = parse_foreign_key(&meta)?;
                    Ok(())
                } else {
                    Err(meta.error("expected `key`, `references`, or `foreign_key`"))
                }
            })?;
        }

        // `key` defaults to `<field>_id` when omitted.
        let fk_sources = match fk_sources {
            Some(sources) => sources,
            None => vec![syn::Ident::new(
                &format!("{field_name}_id"),
                field_name.span(),
            )],
        };

        if fk_sources.is_empty() {
            return Err(syn::Error::new_spanned(
                attr,
                "`key` must name at least one field",
            ));
        }

        // `references` defaults to `id`, the conventional primary key. A
        // composite key cannot be inferred, so it must be spelled out.
        let fk_targets = match fk_targets {
            Some(targets) => {
                if targets.is_empty() {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "`references` must name at least one field",
                    ));
                }

                if fk_sources.len() != targets.len() {
                    return Err(syn::Error::new_spanned(
                        attr,
                        format!(
                            "`key` has {} field(s) but `references` has {} field(s); they must match",
                            fk_sources.len(),
                            targets.len(),
                        ),
                    ));
                }

                targets
            }
            None => {
                if fk_sources.len() != 1 {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "`references` cannot be inferred for a composite `key`; \
                         name the referenced fields with `references = [...]`",
                    ));
                }

                vec![syn::Ident::new("id", field_name.span())]
            }
        };

        let mut foreign_key = vec![];

        for (source, target) in fk_sources.into_iter().zip(fk_targets) {
            let source_idx = names
                .iter()
                .position(|name| name == &source)
                .ok_or_else(|| {
                    syn::Error::new_spanned(
                        &source,
                        format!(
                            "foreign key field `{source}` not found on the model; \
                             add the field or name it explicitly with `key = ...`"
                        ),
                    )
                })?;

            foreign_key.push(ForeignKeyField {
                source: source_idx,
                target,
            });
        }

        Ok(Self {
            ty: ty.clone(),
            foreign_key,
            constraint,
        })
    }
}

/// Parses `foreign_key`, `foreign_key(disabled)`, `foreign_key(on_action = ..)`
/// or `foreign_key(on_delete = .., on_update = ..)`.
fn parse_foreign_key(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<FkConstraint> {
    let attr = Some(meta.path.clone());

    // Bare `foreign_key`: the default constraint, spelled out.
    if !meta.input.peek(syn::token::Paren) {
        return Ok(FkConstraint {
            actions: Some(FkActions::default()),
            attr,
        });
    }

    let mut disabled: Option<syn::Path> = None;
    let mut on_action: Option<FkAction> = None;
    let mut on_delete: Option<FkAction> = None;
    let mut on_update: Option<FkAction> = None;

    meta.parse_nested_meta(|meta| {
        let slot = if meta.path.is_ident("disabled") {
            if disabled.is_some() {
                return Err(meta.error("`disabled` specified more than once"));
            }
            disabled = Some(meta.path.clone());
            return Ok(());
        } else if meta.path.is_ident("on_action") {
            &mut on_action
        } else if meta.path.is_ident("on_delete") {
            &mut on_delete
        } else if meta.path.is_ident("on_update") {
            &mut on_update
        } else {
            return Err(meta.error(
                "expected `disabled`, `on_delete`, `on_update`, or `on_action`",
            ));
        };

        if slot.is_some() {
            return Err(meta.error(format!(
                "`{}` specified more than once",
                meta.path.get_ident().unwrap()
            )));
        }

        let ident: syn::Ident = meta.value()?.parse()?;
        let kind = match ident.to_string().as_str() {
            "restrict" => ReferentialAction::Restrict,
            "cascade" => ReferentialAction::Cascade,
            "set_null" => ReferentialAction::SetNull,
            "set_default" => ReferentialAction::SetDefault,
            "no_action" => ReferentialAction::NoAction,
            _ => {
                return Err(syn::Error::new_spanned(
                    &ident,
                    "expected one of: `restrict`, `cascade`, `set_null`, `set_default`, `no_action`",
                ));
            }
        };
        *slot = Some(FkAction {
            kind,
            ident: Some(ident),
        });
        Ok(())
    })?;

    if let Some(disabled) = disabled {
        if on_action.is_some() || on_delete.is_some() || on_update.is_some() {
            return Err(syn::Error::new_spanned(
                disabled,
                "`foreign_key(disabled)` cannot be combined with referential actions",
            ));
        }
        return Ok(FkConstraint {
            actions: None,
            attr,
        });
    }

    let actions = match on_action {
        Some(action) => {
            if on_delete.is_some() || on_update.is_some() {
                return Err(syn::Error::new_spanned(
                    action.ident.as_ref().unwrap(),
                    "`on_action` cannot be combined with `on_delete` or `on_update`",
                ));
            }
            FkActions {
                on_delete: FkAction {
                    kind: action.kind,
                    ident: action.ident.clone(),
                },
                on_update: action,
            }
        }
        None => FkActions {
            on_delete: on_delete.unwrap_or_default(),
            on_update: on_update.unwrap_or_default(),
        },
    };

    Ok(FkConstraint {
        actions: Some(actions),
        attr,
    })
}

fn parse_idents(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<Vec<syn::Ident>> {
    let value = meta.value()?;

    if value.peek(syn::token::Bracket) {
        let content;
        syn::bracketed!(content in value);
        let punctuated =
            syn::punctuated::Punctuated::<syn::Ident, syn::Token![,]>::parse_terminated(&content)?;
        Ok(punctuated.into_iter().collect())
    } else {
        Ok(vec![value.parse::<syn::Ident>()?])
    }
}
