use crate::Session;

#[derive(Default)]
pub struct World {
	pub dimension: String,
}

pub fn world(cx: &mut Session) -> &mut World {
	cx.state::<World>()
}
