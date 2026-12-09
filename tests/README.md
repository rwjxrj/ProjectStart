# tests/

测试文件放这里。

- **集成测试**：`tests/*.rs` 是 cargo 的集成测试 crate，只能访问 crate 的公开 API（`projectstart` 的 `pub` 项）。跑法：`cargo test --release`。
- **单元测试**：仍内联在源文件末尾的 `#[cfg(test)] mod tests`（如 `src/gui.rs` 测私有函数 `decode_line`），不搬到这里——集成测试拿不到私有符号。
- **辅助脚本**：一次性的验证/探针脚本也可放这里，但别提交临时产物。
