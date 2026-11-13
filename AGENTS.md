# 项目规则

本文件适用于整个仓库。

## 工程目标

Moana 承诺硬实时保证，以高性能、低延迟和可预测的执行时间为核心工程目标，同时重视代码清晰性、
架构可维护性和长期演进能力。设计、实现、修改或评审时，应据此评估影响；发现潜在性能回退、
不必要的分配或复制、执行时间波动、重复实现或架构劣化时，应主动指出，并说明其影响与取舍。

## 构建 profile

所有编译类命令（`build`、`check`、`clippy`、`test`、`doc`、`run` 等）只使用 release profile，
命令一律带 `--release`。不使用 dev profile，也不在 `Cargo.toml`、生成工程、板型目录或工具中
提供 dev/debug 构建路径。`cargo xtask` 的各子命令已固定使用 release，不提供 profile 选项；
单独运行的 Cargo 命令，包括局部测试和临时检查，同样适用本规则。

## 验证要求

TODO

### 验证失败与环境限制

不得通过忽略退出码、关闭 lint、压制警告、缩减规定矩阵或放宽超时来绕过失败。失败后应先判断
其是否由本次改动引入：由本次改动引入的问题必须修复；确认是既有问题或与本次改动无关时，不得
擅自扩大修改范围，应保留失败证据并在交付说明中列出命令、失败项和判断依据。此时不得宣称相关
验证已经通过。

若受环境、工具链或硬件限制无法执行要求的验证，必须说明未验证的命令、配置和具体原因，不得
宣称已经完成验证。验证命令若改动了本次任务范围外的文件，应先区分工具生成结果与用户已有改动，
不得覆盖或提交无关改动。

## 编码规范

### 目标条件边界

只对依赖目标平台的实现使用条件编译，纯 Rust 通用代码和通用宏不添加无关的目标限制。

| 范围 | 目标条件 |
| --- | --- |
| `crates/`（用户态与内核态共用） | `all(target_arch = "aarch64", target_os = "none")`，不限制 `target_abi` |
| `moana/` 及内核专用宏生成的目标代码 | 上述条件，并要求 `target_abi = "softfloat"` |
| `moana_ldr/`（启动加载器）及加载器专用宏生成的目标代码 | 上述条件，并要求 `target_abi = "softfloat"` |
| `moana_std/` 及用户态专用宏生成的目标代码 | 上述条件，并要求 `target_abi = ""` |

- 过程宏自身在宿主运行，目标条件应写在展开后的代码中。
- `tools/` 按宿主编译，不用目标镜像的 cfg 限制工具自身。生成器和 linker 可以读取
  Cargo 的 `CARGO_CFG_TARGET_*` 等目标信息，以选择输出内容。

调用真实架构实现的测试应遵守相同的平台边界；宿主无法执行的路径应在目标侧验证，不能用
测试专用空实现绕过边界，也不能把未执行的目标测试算作宿主测试通过。

### 测试位置

可以按 crate 单独运行测试（如 `cargo test --release -p <crate>`），但局部测试不替代交付前验证。

私有函数及其他内部实现的测试只能在被测实现所在的源码文件中，以 `#[cfg(test)]` 内嵌单元测试
编写，不得拆分为独立测试模块文件。

对外公开的函数、类型、方法、常量和静态变量等接口，其测试必须放在对应 crate 的 `tests/`
目录下，通过该 crate 的公开接口进行测试，不得通过引入私有源码或测试专用导出绕过边界。
用于验证公开接口行为或编译约束的文档测试也属于公开接口测试，应按此规则组织。

以 crate 外部能否访问被测项判断公开性：`pub(crate)`、`pub(super)` 等受限可见项，以及
私有模块中未公开导出的项属于内部实现。测试私有实现时，使用公开类型构造输入不改变测试归属。

不得为了测试私有功能而扩大生产接口的可见性，或增加测试专用导出。为解决测试工具链与
allocator、panic handler 冲突所必需的 `#[cfg(not(test))]` 编译适配不受此限制。

### `mod.rs` 只作为导出门面

该约束用于让模块入口稳定表达边界，避免实现散落在目录入口中，从而降低查找、评审和重构成本。

除模块级文档和属性外，`mod.rs` 只允许包含私有子模块声明 `mod xxx;`，以及带可见性的重导出，
例如 `pub use`、`pub(crate) use`、`pub(super) use` 或 `pub(in path) use`。子模块声明和重导出
可以带 `#[cfg(...)]` 等属性。

```rust
mod foo;
mod bar;

pub use foo::Foo;
pub(crate) use bar::helper;
```

禁止在 `mod.rs` 中直接写私有 `use xxx;`，也禁止定义函数、类型、常量、静态变量、trait、impl、
宏或业务逻辑。具体实现必须放在独立的 `.rs` 文件中；`mod.rs` 只负责组织子模块并形成稳定、清晰
的导出门面。子模块一律私有声明，禁止 `pub mod`、`pub(crate) mod` 等任何带可见性的子模块
声明，对外可见性只能通过带可见性的 `use` 精确导出。

### 调用点路径最多二段

该约束用于缩短调用点噪声，并让模块依赖集中体现在文件顶部的 `use` 中，从而使依赖关系和重构
影响更容易审查。

在表达式、类型、模式和 trait bound 等代码位置调用或引用普通项时，路径最多包含两段，即最多
包含一个 `::`。同模块的项直接使用 `item`；跨模块时，先通过完整的 `use` 路径导入目标所在模块，
再使用 `module::item`：

```rust
use crate::aaaa::bbbb;

bbbb::cccc();
```

禁止在调用点写 `aaaa::bbbb::cccc()`。该规则适用于函数、类型、trait、常量、静态变量、枚举
变体和关联项等普通项，具体边界如下：

- `Enum::Variant`、`Type::associated_item`、`Self::item` 和 `T::Assoc` 均为两段路径，允许使用。
- `module::Type::associated_item` 和 `module::Enum::Variant` 超过两段，必须先导入 `Type` 或
  `Enum`，再使用 `Type::associated_item` 或 `Enum::Variant`。
- 完全限定语法可写成 `<Type as Trait>::item`；其中 `Type` 和 `Trait` 自身若需要路径，仍应先
  导入，使其各自不超过两段。
- `use` 路径、宏调用路径、属性路径和文档内链接不受此限制。测试、示例和 benchmark 中的普通
  Rust 代码仍适用本规则。
- 本仓库生成器产出的代码同样适用本规则，按“生成文件”一节修改生成源。
- 导入必须逐项写出，禁止任何 glob 导入（`use xxx::*`），包括 `pub use` 再导出和测试中的
  `use super::*`。

仅有以下例外，不得再增加：

- `macro_rules!` 宏体中以 `$crate` 开头的路径允许使用普通项的完整路径。
- `#[syscall]` 登记常量的类型标注 `crate::syscall::abi::SyscallEntry`：它位于模块级，无法
  使用块内导入，又不应要求调用方额外导入。

### 注释换行

rustfmt 不负责注释折行（它只能在空格处断行，会把中文句子断在中间），普通注释和文档注释的
换行由编写者负责：

- 每行连同缩进和注释前缀（`//`、`///`、`//!`）不超过 100 列，中文字符和全角标点按 2 列计。
- 同一段落或同一列表项跨行时，除最后一行外，每行都必须以中文标点 `，`、`。`、`；`、`：`、
  `！`、`？` 或 `、` 结尾；不得在词语中间、中英文之间或行内代码前后断开。
- 一句话在宽度内找不到可以断开的标点时，应拆分或改写句子，不得为满足宽度生硬断行。
- 列表项的续行缩进与该项正文的起始位置对齐。
- 文档注释中的代码块、表格行、链接和 URL 无法断开时允许超宽。

### Cargo 依赖分组与排序

该约束用于让依赖来源一眼可辨，并使增删依赖时的 diff 位置唯一、易于评审。

所有依赖的版本、路径和 features 统一在根 `Cargo.toml` 的 `[workspace.dependencies]` 中声明；
成员 crate 只写 `xxx.workspace = true`，需要额外 features 时在此基础上追加 `features = [...]`。
仓库内 crate 在 `[workspace.dependencies]` 中一律声明 `default-features = false`，由使用方按需
开启 feature；成员 crate 无法关闭 workspace 层已开启的默认 feature。第三方依赖按各自需要声明。

依赖按来源分组，组的先后顺序固定如下：

1. 仓库内 `crates/` 下的 crate。
2. 仓库内 `macros/` 下的 crate。
3. 仓库内 `tools/` 下的 crate。
4. 第三方 std 依赖。
5. 第三方过程宏支撑依赖（如 `proc-macro2`、`quote`、`syn`）。

- 每组内部按 crate 名的 ASCII 字典序排列。
- `[workspace.dependencies]` 中每组以固定的中文注释标题开头，组间空一行；暂无依赖的组保留
  其标题，便于新增时定位。
- 成员 crate 的 `[dependencies]`、`[dev-dependencies]`、`[build-dependencies]` 及带目标条件的
  依赖表各自独立应用相同的分组与顺序；组间空一行，不写注释标题，没有依赖的组直接省略。
- `features` 数组内的项同样按字母序排列。

```toml
[workspace.dependencies]
# crates
moa_sizes = { path = "crates/moa_sizes", version = "0.9", default-features = false }

# macros
moa_rt_macros = { path = "macros/moa_rt_macros", version = "0.9", default-features = false }

# tools
moaterm = { path = "tools/moaterm", version = "0.9", default-features = false }

# 第三方依赖（std）
clap = { version = "4", features = ["derive"] }
serde_json = "1.0"

# 第三方 macro 依赖
proc-macro2 = "1.0"
quote = "1.0"
```

```toml
[dependencies]
moa_sizes.workspace = true

moaterm.workspace = true

clap.workspace = true
serde_json.workspace = true
```

## 生成文件

修改文件前应确认其是否由构建脚本、代码生成器或模板生成。带有“generated”或“do not edit”等
标记，或能够由仓库工具稳定重建的文件，不得直接作为修改源；应修改对应生成器、模板或输入，
再通过生成流程更新输出。

仓库内受版本控制的生成结果必须与生成源保持同步，不得仅更新其中一方。修改生成器或模板后，
除执行前述验证外，还应运行其所属工具提供的生成或生成项目检查；若仓库没有统一命令，应在交付
说明中记录实际使用的生成命令。外部工具的生成物有问题时，在调用边界处理，不手工修补生成物。

## 1.0 前兼容性策略

项目到达 1.0 之前不承诺向后兼容。新设计更符合工程目标时，应直接替换旧设计，并同步更新仓库内
所有调用点、测试、文档、模板和生成代码；不得以任何形式保留新旧并存，包括旧 API 别名、弃用
转发、过渡 shim、双轨接口、旧配置解析、旧 ABI 兼容层或保留旧行为的 feature。命名、签名、
模块结构和 ABI 均可破坏性调整，评估改动时不以既有接口兼容性为约束，也不因猜测外部代码仍在
使用旧接口而降低设计质量。1.0 后再单独制定稳定性与兼容性策略。

## 提交格式

提交标题使用英文，正文使用中文。`type` 应选择与修改性质匹配的英文类别，例如 `feat`、`fix`、
`refactor`、`perf`、`test`、`docs` 或 `chore`。格式模板如下：

```txt
<type>(<scope>): <English summary>

[可选：用一小段中文说明修改背景、原因或目标。]

- 具体修改条目一，过长时在合适的语义位置换行，
  续行缩进两个空格。
- 具体修改条目二。
```

`scope` 仅在修改能明确归属某个模块或子系统时填写；没有具体模块时，省略整个 `(<scope>)`
（包括括号），标题写成 `<type>: <English summary>`。背景说明和修改条目也为可选内容；标题
已经能够完整表达修改时，可以省略整个正文。

修改条目统一以连字符 `-` 和一个空格开头，每个条目只说明一项主要变化，并以中文句号结尾。
正文每行应控制在 75 个字符以内；超过时在合适的语义位置换行，续行缩进两个空格，与上一行
条目正文的起始位置对齐。相邻条目之间不留空行，也不要为了满足长度限制生硬断句。
