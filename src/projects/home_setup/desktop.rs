//! The desktop's side of home setup: it asks the flow daemon, shows where
//! it stands, and opens the project once done.

use super::Standing;

impl crate::Gerdr {
    /// Project `project`'s home setup stands so now, the daemon says.
    pub(crate) fn home_setup_came(&mut self, _project: &str, _standing: Standing) {}
}
