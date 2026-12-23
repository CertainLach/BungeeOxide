use crate::Session;
use crate::generated::convert::{v26_3 as a, v26_4 as b};
use crate::pds::convert::Result;

type Old = a::command_node_extra_node_data_v2_properties::Ty;
type New = b::command_node_extra_node_data_v2_properties::Ty;
const CHEST: i32 = 2;
const COMMAND_PREDICATE: i32 = 3;
const COMMAND_MODIFIER: i32 = 4;
const COMMAND_SLOT_SOURCE: i32 = 5;
const COMMAND_COMPUTE_DEFAULT: i32 = 6;

