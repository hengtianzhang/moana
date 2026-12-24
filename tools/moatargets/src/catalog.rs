//! Generate a catalog enum and lookup methods from a single definition.

/// Generate a catalog enum from an entry list or an exhaustive lookup for an existing enum.
macro_rules! catalog {
    (
        $(#[$enum_doc:meta])* pub enum $catalog:ident;
        $(#[$fn_doc:meta])* fn $method:ident -> $def:ty;
        $( $(#[$doc:meta])* $name:ident => $definition:expr, )*
    ) => {
        $(#[$enum_doc])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum $catalog { $( $(#[$doc])* $name, )* }

        impl $catalog {
            /// All entries, generated from the same definition.
            pub const ALL: &[Self] = &[$(Self::$name,)*];

            $(#[$fn_doc])*
            pub const fn $method(self) -> $def {
                match self { $(Self::$name => $definition,)* }
            }
        }
    };

    (
        $(#[$fn_doc:meta])* pub const fn $method:ident($catalog:ident) -> $def:ty;
        $( $name:ident => $definition:expr, )*
    ) => {
        $(#[$fn_doc])*
        pub const fn $method(item: $catalog) -> $def {
            match item { $($catalog::$name => $definition,)* }
        }
    };
}

pub(crate) use catalog;
