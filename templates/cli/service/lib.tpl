use axvora::prelude::*;

pub struct {struct_name}Service;

impl {struct_name}Service {{
    pub fn descriptor() -> ServiceDescriptor {{
        ServiceDescriptor::new(ServiceId::new("{name}").expect("valid service id"), env!("CARGO_PKG_VERSION"))
    }}
}}
