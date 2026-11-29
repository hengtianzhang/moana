//! 由单份定义生成目录枚举和查找方法。

/// 由条目清单生成目录枚举，或为已有枚举生成穷举的定义查询。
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
            /// 全部条目，由定义同时生成。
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
