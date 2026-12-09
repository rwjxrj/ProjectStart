/// 单个项目启动成功
#[derive(Debug, Clone, PartialEq)]
pub struct StartOk {
    pub id: String,
    pub name: String,
    pub pid: u32,
    /// 是否本次新起（false = 原本就在跑）
    pub fresh: bool,
}

/// 单个项目启动失败：项目已经在表里登记失败原因，不中断同组其它项目
#[derive(Debug, Clone, PartialEq)]
pub struct StartFail {
    pub id: String,
    pub name: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StartOutcome {
    Started(StartOk),
    Failed(StartFail),
}

/// 启动对象：组（按配置顺序 + 组内延迟）或单个项目
#[derive(Debug, Clone, PartialEq)]
pub enum UpTarget {
    Group(String),
    Project(String),
}

/// 停止对象
#[derive(Debug, Clone, PartialEq)]
pub enum DownRequest {
    All,
    Group(String),
    Project(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DownOutcome {
    All,
    Group(Vec<String>),
    Project(bool),
}

/// 状态行：配置里的项目与进程表快照的连接结果
#[derive(Debug, Clone, PartialEq)]
pub struct StatusRow {
    pub id: String,
    pub name: String,
    pub group: Option<String>,
    pub port: Option<u16>,
    pub running: bool,
    pub pid: Option<u32>,
    pub started: Option<u64>,
}