//! Port of `MemberUtils.isUserGenerated`.

use super::context::{is_synthetic, ClassContext, ACC_PRIVATE};
use crate::classfile::{Attribute, Member};

impl ClassContext<'_> {
    pub fn is_user_generated(&self) -> bool {
        !self.has_generated_annotation(&self.class.attributes)
    }

    /// Private synthetic methods may be lambda bodies, so they count as written by the user.
    pub fn is_user_generated_method(&self, method: &Member) -> bool {
        (!is_synthetic(method) || method.access & ACC_PRIVATE != 0)
            && !self.has_generated_annotation(&method.attributes)
    }

    pub fn is_user_generated_field(&self, field: &Member) -> bool {
        !is_synthetic(field) && !self.has_generated_annotation(&field.attributes)
    }

    fn has_generated_annotation(&self, attributes: &[Attribute]) -> bool {
        self.java_annotations(attributes).iter().any(|a| a.descriptor.ends_with("/Generated;"))
    }
}
