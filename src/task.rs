#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskState {
    Ready,
    Running,
    Blocked,
    Terminated,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskInfo {
    pub id: u64,
    pub state: TaskState,
    pub kernel_stack_top: u64,
}

impl TaskInfo {
    pub const fn new(id: u64, kernel_stack_top: u64) -> Option<Self> {
        if id == 0 || kernel_stack_top == 0 || kernel_stack_top & 0xf != 0 {
            None
        } else {
            Some(Self {
                id,
                state: TaskState::Ready,
                kernel_stack_top,
            })
        }
    }
}
