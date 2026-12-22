use std::{
	any::Any,
	collections::BTreeMap,
	fmt::{Debug, Display},
	marker::PhantomData,
	sync::Arc,
};

use pds_bytes_runtime::{Backing, Input, Output, Result};

pub trait ExtensionKind: 'static {
	type Id: Ord + Display;
	const NAME: &'static str;
}

pub trait ExtensionCodec<K: ExtensionKind>: 'static {
	type Value: Debug + PartialEq + Send + Sync + 'static;
	const NAME: &'static str;

	fn serialize(value: &Self::Value, output: &mut Output) -> Result<()>;
	fn deserialize(input: &mut Input) -> Result<Self::Value>;
	fn size_of(value: &Self::Value) -> usize;
}

trait ErasedValue: Debug + Send + Sync {
	fn name(&self) -> &'static str;
	fn value(&self) -> &dyn Any;
	fn equals(&self, other: &dyn Any) -> bool;
	fn serialize(&self, output: &mut Output) -> Result<()>;
	fn size_of(&self) -> usize;
}

struct Typed<K: ExtensionKind, C: ExtensionCodec<K>> {
	value: C::Value,
	codec: PhantomData<fn() -> (K, C)>,
}

impl<K: ExtensionKind, C: ExtensionCodec<K>> Debug for Typed<K, C> {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.debug_tuple(C::NAME).field(&self.value).finish()
	}
}

impl<K: ExtensionKind, C: ExtensionCodec<K>> ErasedValue for Typed<K, C> {
	fn name(&self) -> &'static str {
		C::NAME
	}
	fn value(&self) -> &dyn Any {
		&self.value
	}
	fn equals(&self, other: &dyn Any) -> bool {
		other.downcast_ref::<C::Value>() == Some(&self.value)
	}
	fn serialize(&self, output: &mut Output) -> Result<()> {
		C::serialize(&self.value, output)
	}
	fn size_of(&self) -> usize {
		C::size_of(&self.value)
	}
}

pub struct Extension<K>(Arc<dyn ErasedValue>, PhantomData<fn() -> K>);

impl<K: ExtensionKind> Extension<K> {
	pub fn new<C: ExtensionCodec<K>>(value: C::Value) -> Self {
		let value = Typed::<K, C> {
			value,
			codec: PhantomData,
		};
		Self(Arc::new(value), PhantomData)
	}
	pub fn name(&self) -> &'static str {
		self.0.name()
	}
	pub fn get<C: ExtensionCodec<K>>(&self) -> Option<&C::Value> {
		if self.name() != C::NAME {
			return None;
		}
		self.0.value().downcast_ref()
	}
}

impl<K> Clone for Extension<K> {
	fn clone(&self) -> Self {
		Self(self.0.clone(), PhantomData)
	}
}

impl<K> Debug for Extension<K> {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		self.0.fmt(f)
	}
}

impl<K> PartialEq for Extension<K> {
	fn eq(&self, other: &Self) -> bool {
		self.0.name() == other.0.name() && self.0.equals(other.0.value())
	}
}

type Decode<K> = fn(&mut Input) -> Result<Extension<K>>;

pub struct ExtensionRegistry<K: ExtensionKind> {
	decoders: BTreeMap<K::Id, Decode<K>>,
}

impl<K: ExtensionKind> ExtensionRegistry<K> {
	const EMPTY: &'static Self = &Self::new();

	pub const fn new() -> Self {
		Self {
			decoders: BTreeMap::new(),
		}
	}
	pub fn with<C: ExtensionCodec<K>>(mut self, id: K::Id) -> Self {
		self.decoders
			.insert(id, |input| C::deserialize(input).map(Extension::new::<C>));
		self
	}
}

impl<K: ExtensionKind> Default for ExtensionRegistry<K> {
	fn default() -> Self {
		Self::new()
	}
}

pub trait Get<T> {
	fn get(&self) -> &T;
}

impl<T> Get<T> for T {
	fn get(&self) -> &T {
		self
	}
}

impl<K: ExtensionKind> Get<ExtensionRegistry<K>> for &[u8] {
	fn get(&self) -> &ExtensionRegistry<K> {
		ExtensionRegistry::EMPTY
	}
}

pub struct WithExtensions<'i, E> {
	data: &'i [u8],
	extensions: &'i E,
}

impl<'i, E> WithExtensions<'i, E> {
	pub fn input(data: &'i [u8], extensions: &'i E) -> Input<'i, Self> {
		Input::over(Self { data, extensions })
	}
}

impl<'i, E> Backing<'i> for WithExtensions<'i, E> {
	type Slice = &'i [u8];

	fn bytes(&self) -> &[u8] {
		self.data
	}
	fn slice(&self, start: usize, end: usize) -> &'i [u8] {
		&self.data[start..end]
	}
	fn of(&self, data: &'i [u8]) -> Self {
		Self {
			data,
			extensions: self.extensions,
		}
	}
}

impl<K: ExtensionKind, E: Get<ExtensionRegistry<K>>> Get<ExtensionRegistry<K>>
	for WithExtensions<'_, E>
{
	fn get(&self) -> &ExtensionRegistry<K> {
		self.extensions.get()
	}
}

#[derive(Debug, thiserror::Error)]
pub enum ExtensionError {
	#[error("no codec is registered for {kind} {id}")]
	Unknown { kind: &'static str, id: String },
	#[error(transparent)]
	Codec(#[from] pds_bytes_runtime::Error),
}

pub mod pds_ExtensionError {
	pub type Ty = super::ExtensionError;
}

fn read<'i, K, B>(input: &mut Input<'i, B>, id: &K::Id) -> Result<Extension<K>, ExtensionError>
where
	K: ExtensionKind,
	B: Backing<'i, Slice = &'i [u8]> + Get<ExtensionRegistry<K>>,
{
	let decode =
		*input
			.backing()
			.get()
			.decoders
			.get(id)
			.ok_or_else(|| ExtensionError::Unknown {
				kind: K::NAME,
				id: id.to_string(),
			})?;
	Ok(input.plain(decode)?)
}

#[derive(Debug)]
pub struct EntityMetadata;

impl ExtensionKind for EntityMetadata {
	type Id = i32;
	const NAME: &'static str = "entity metadata type";
}

pub mod pds_metadataExtension {
	use super::*;
	pub type Ty = Extension<EntityMetadata>;
	pub struct Args<'a> {
		pub r#type: &'a i32,
	}
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		value.0.serialize(output)
	}
	pub fn deserialize<'i, B>(
		input: &mut Input<'i, B>,
		args: Args<'_>,
	) -> Result<Ty, ExtensionError>
	where
		B: Backing<'i, Slice = &'i [u8]> + Get<ExtensionRegistry<EntityMetadata>>,
	{
		read(input, args.r#type)
	}
	pub fn size_of(value: &Ty) -> usize {
		value.0.size_of()
	}
}

#[cfg(test)]
mod tests {
	use super::{pds_metadataExtension::*, *};

	struct Mana;
	impl ExtensionCodec<EntityMetadata> for Mana {
		type Value = u8;
		const NAME: &'static str = "mymod:mana";

		fn serialize(value: &u8, output: &mut Output) -> Result<()> {
			output.write(&[*value]);
			Ok(())
		}
		fn deserialize(input: &mut Input) -> Result<u8> {
			input.read()
		}
		fn size_of(_: &u8) -> usize {
			1
		}
	}

	struct Stamina;
	impl ExtensionCodec<EntityMetadata> for Stamina {
		type Value = u8;
		const NAME: &'static str = "mymod:stamina";

		fn serialize(value: &u8, output: &mut Output) -> Result<()> {
			Mana::serialize(value, output)
		}
		fn deserialize(input: &mut Input) -> Result<u8> {
			Mana::deserialize(input)
		}
		fn size_of(value: &u8) -> usize {
			Mana::size_of(value)
		}
	}

	fn unknown(result: Result<Ty, ExtensionError>) -> String {
		match result {
			Err(e @ ExtensionError::Unknown { .. }) => e.to_string(),
			other => panic!("{other:?}"),
		}
	}

	#[test]
	fn registered_types_round_trip_and_leave_the_rest() {
		let registry = ExtensionRegistry::new().with::<Mana>(256);
		let mut input = WithExtensions::input(&[7, 9], &registry);
		let value = deserialize(&mut input, Args { r#type: &256 }).unwrap();
		assert_eq!(input.read().unwrap(), 9);
		assert_eq!(value, Extension::new::<Mana>(7));
		assert_eq!(value.get::<Mana>(), Some(&7));
		let mut output = Output::new();
		serialize(&value, &mut output).unwrap();
		assert_eq!(output.as_slice(), [7]);
		assert_eq!(size_of(&value), 1);
	}

	#[test]
	fn types_sharing_a_representation_stay_apart() {
		let value = Extension::new::<Mana>(7);
		assert_eq!(value.get::<Stamina>(), None);
		assert_ne!(value, Extension::new::<Stamina>(7));
		assert_ne!(value, Extension::new::<Mana>(8));
	}

	#[test]
	fn unknown_types_and_codec_failures_are_errors() {
		let registry = ExtensionRegistry::new().with::<Mana>(256);
		let args = |id| Args { r#type: id };
		assert_eq!(
			unknown(deserialize(&mut Input::new(&[7]), args(&256))),
			"no codec is registered for entity metadata type 256"
		);
		assert_eq!(
			unknown(deserialize(
				&mut WithExtensions::input(&[7], &registry),
				args(&257)
			)),
			"no codec is registered for entity metadata type 257"
		);
		assert!(matches!(
			deserialize(&mut WithExtensions::input(&[], &registry), args(&256)),
			Err(ExtensionError::Codec(_))
		));
	}

	#[test]
	fn nested_inputs_keep_the_registry() {
		let registry = ExtensionRegistry::new().with::<Mana>(256);
		let input = WithExtensions::input(&[7, 9], &registry);
		let mut nested = input.take(1).unwrap();
		assert!(deserialize(&mut nested, Args { r#type: &256 }).is_ok());
	}
}
