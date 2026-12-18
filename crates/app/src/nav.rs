use ne_model::{NodeId, ROOT};

#[derive(Debug, Clone, Copy)]
pub struct Nav {
    pub cwd: NodeId,
    pub selected: Option<NodeId>,
}

impl Default for Nav {
    fn default() -> Self {
        Self {
            cwd: ROOT,
            selected: None,
        }
    }
}
