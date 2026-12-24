use pds2_core::{ast, hir, mir};
use serde_json::json;

fn upgraded(protocol: serde_json::Value) -> String {
	let block =
		pds2_specializer_protodef::upgrade(protocol, &bungeeoxide_pds2::upgraders()).unwrap();
	ast::format(&block)
}

#[test]
fn natives_of_an_enclosing_scope_are_not_declared() {
	let upgraded = |natives: &str| {
		let mut upgraders = bungeeoxide_pds2::upgraders();
		upgraders.enclosed_by(&ast::parse(natives).unwrap());
		let protocol = json!({
			"types": {
				"UUID": "native",
				"lpVec3": "native",
				"container": "native",
				"Entry": ["container", [
					{ "name": "id", "type": "UUID" },
					{ "name": "speed", "type": "lpVec3" }
				]]
			}
		});
		pds2_specializer_protodef::upgrade(protocol, &upgraders).map(|b| ast::format(&b))
	};
	insta::assert_snapshot!(
		upgraded("def_native(UUID) { repr(rust::default) { layout(size: 16, align: 16); }; };")
			.unwrap()
	);
	assert!(upgraded("@view borrow def_native(lpVec3);").is_ok());
	insta::assert_snapshot!(
		"natives_of_an_enclosing_scope_keep_their_attributes",
		upgraded("def_native(lpVec3);").expect_err("should be rejected")
	);
}

#[test]
fn natives_with_default_types_are_imported() {
	let text = upgraded(json!({
		"types": {
			"varint": "native",
			"u8": "native",
			"container": "native",
			"registryEntryHolder": "native",
			"registryEntryHolderSet": "native",
			"Entry": ["container", [
				{ "name": "holder", "type": ["registryEntryHolder", {
					"baseName": "id", "otherwise": { "name": "data", "type": "u8" }
				}] },
				{ "name": "set", "type": ["registryEntryHolderSet", {
					"base": { "name": "name", "type": "u8" }, "otherwise": { "name": "ids", "type": "varint" }
				}] }
			]]
		}
	}));
	assert!(!text.contains("def_native"), "{text}");
	let reg = bungeeoxide_pds2::registry();
	let ast = ast::parse(&text).unwrap();
	mir::from_hir(&hir::parse_ast(ast, &reg).unwrap(), &reg).unwrap();
}
