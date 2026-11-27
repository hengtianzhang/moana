//! 由单份定义生成目录枚举和查找方法。

/// 由一份“变体 => 定义”清单同时生成目录枚举、全部条目和取值方法，避免枚举和数据表漂移。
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
    }
}

pub(crate) use catalog;
