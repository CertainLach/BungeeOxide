import java.io.*;
import java.lang.classfile.*;
import java.lang.classfile.constantpool.*;
import java.lang.classfile.instruction.*;
import java.lang.constant.*;
import java.util.*;
import java.util.stream.*;
import java.util.zip.*;

void main(String[] jars) throws Exception {
	for (var jar : jars) {
		var classes = new TreeMap<String, ClassModel>();
		load(new FileInputStream(jar), classes);
		IO.println(shown(new Keys(classes)));
	}
}

String shown(Keys keys) {
	var types = keys.types();
	var shown = new TreeSet<String>();
	for (var name : keys.found.keySet()) shown.addAll(keys.line(name));
	for (var name : types.values()) shown.addAll(keys.line(name));
	var classes = shown.stream().map(c -> quoted(c) + ": {\"parent\": " + quoted(keys.parent(c)) + ", \"keys\": ["
		+ join(keys.found.getOrDefault(c, List.of()).stream().map(k -> "[" + join(Arrays.stream(k).map(this::quoted)) + "]")) + "]}");
	return "{\"types\": {" + join(types.entrySet().stream().map(e -> quoted(e.getKey()) + ": " + quoted(e.getValue())))
		+ "}, \"serializers\": [" + join(keys.serializers().stream().map(this::quoted)) + "], \"classes\": {" + join(classes) + "}}";
}

String quoted(String s) {
	return "\"" + s + "\"";
}

String join(Stream<String> items) {
	return items.collect(Collectors.joining(", "));
}

void load(InputStream file, Map<String, ClassModel> classes) throws IOException {
	var jar = new ZipInputStream(file);
	for (var e = jar.getNextEntry(); e != null; e = jar.getNextEntry()) {
		if (e.getName().matches("META-INF/versions/.*/server-.*\\.jar")) load(jar, classes);
		else if (e.getName().matches("[^/]+\\.class|net/minecraft/.*\\.class")) {
			var c = ClassFile.of().parse(jar.readAllBytes());
			classes.put(c.thisClass().asInternalName(), c);
		}
	}
}

static class Keys {
	static final String WATCH = "(ILjava/lang/Object;)V";
	static final String KEY = "Lnet/minecraft/resources/ResourceKey;";
	final Map<String, ClassModel> classes;
	final Map<String, List<String[]>> found = new TreeMap<>();
	String serializers;

	Keys(Map<String, ClassModel> classes) {
		this.classes = classes;
		var owners = new HashMap<String, Integer>();
		for (var c : classes.values()) calls(c, i -> (defines(i) || i.type().equalsString(WATCH)) && classes.containsKey(i.owner().asInternalName()), (_, i) -> owners.merge(i.owner().asInternalName(), 1, Integer::sum));
		var modern = owners.keySet().stream().filter(o -> !legacy(o)).max(Comparator.comparing(owners::get));
		var owner = modern.filter(o -> owners.get(o) > 50).orElseGet(() -> Collections.max(owners.keySet(), Comparator.comparing(owners::get)));
		var added = added(owner);
		for (var c : classes.values()) {
			var name = c.thisClass().asInternalName();
			if (name.equals(owner)) continue;
			var out = new ArrayList<String[]>();
			calls(c, i -> i.owner().asInternalName().equals(owner), (code, i) -> {
				if (defines(i)) out.add(defined(code, i));
				else if (i.type().equalsString(WATCH) && i.name().equals(added) || i.type().equalsString("(II)V")) out.add(watched(code, i, owner));
			});
			if (!out.isEmpty()) found.put(name, out);
		}
	}

	Utf8Entry added(String owner) {
		var names = new HashMap<Utf8Entry, Integer>();
		for (var c : classes.values()) for (var m : c.methods()) if (m.methodName().equalsString("<init>")) m.code().ifPresent(code -> {
			for (var e : code) if (e instanceof InvokeInstruction i && i.owner().asInternalName().equals(owner) && i.type().equalsString(WATCH)) names.merge(i.name(), 1, Integer::sum);
		});
		return names.isEmpty() ? null : Collections.max(names.keySet(), Comparator.comparing(names::get));
	}

	boolean legacy(String owner) {
		return classes.containsKey(owner) && classes.get(owner).methods().stream().anyMatch(m -> m.methodType().equalsString(WATCH));
	}

	static boolean defines(InvokeInstruction i) {
		return i.opcode() == Opcode.INVOKESTATIC && i.type().stringValue().matches("\\(Ljava/lang/Class;L(?!java/)[^;]+;\\)L(?!java/)[^;]+;");
	}

	static void calls(ClassModel c, java.util.function.Predicate<InvokeInstruction> wanted, java.util.function.BiConsumer<List<CodeElement>, InvokeInstruction> run) {
		for (var m : c.methods()) m.code().ifPresent(code -> {
			var all = code.elementList();
			for (var e : all) if (e instanceof InvokeInstruction i && wanted.test(i)) run.accept(all, i);
		});
	}

	String[] defined(List<CodeElement> code, InvokeInstruction call) {
		String owner = "", type = "", field = "";
		for (var e : code.subList(0, code.indexOf(call))) {
			if (e instanceof ConstantInstruction.LoadConstantInstruction l && l.constantEntry() instanceof ClassEntry k) owner = k.asInternalName();
			if (e instanceof FieldInstruction f && f.opcode() == Opcode.GETSTATIC) {
				type = f.name().stringValue();
				serializers = f.owner().asInternalName();
			}
		}
		for (var e : code.subList(code.indexOf(call), code.size())) {
			if (e instanceof FieldInstruction f && f.opcode() == Opcode.PUTSTATIC) {
				field = f.name().stringValue();
				break;
			}
		}
		return new String[] { field, type, owner };
	}

	String[] watched(List<CodeElement> code, InvokeInstruction call, String owner) {
		String key = "", type = "";
		var made = false;
		for (var e : code.subList(0, code.indexOf(call))) {
			if (e instanceof FieldInstruction f && f.type().stringValue().equals("L" + owner + ";")) {
				key = type = "";
				made = false;
			} else if (e instanceof InvokeInstruction i && i.type().stringValue().endsWith(")L" + owner + ";")) {
				key = type = "";
				made = false;
			} else if (e instanceof ConstantInstruction k && key.isEmpty()) key = String.valueOf(k.constantValue());
			else if (made) continue;
			else if (e instanceof NewObjectInstruction n) {
				type = n.className().asInternalName();
				made = true;
			} else if (e instanceof InvokeInstruction i && i.name().equalsString("valueOf")) type = i.owner().asInternalName();
			else if (e instanceof ConstantInstruction k) type = k.constantValue() instanceof String ? "java/lang/String" : String.valueOf(k.constantValue());
			else if (e instanceof FieldInstruction f && !f.typeSymbol().isPrimitive()) type = f.typeSymbol().descriptorString();
		}
		return new String[] { key, type, call.type().stringValue() };
	}

	String parent(String name) {
		return classes.get(name).superclass().map(ClassEntry::asInternalName).orElse("");
	}

	List<String> line(String name) {
		var out = new ArrayList<String>();
		for (var c = name; classes.containsKey(c); c = parent(c)) out.add(c);
		return out;
	}

	boolean entity(String name) {
		return line(name).stream().anyMatch(found::containsKey);
	}

	List<String> serializers() {
		var out = new ArrayList<String>();
		if (serializers != null) for (var m : classes.get(serializers).methods()) if (m.methodName().equalsString("<clinit>")) for (var e : m.code().get()) {
			if (e instanceof FieldInstruction f && f.opcode() == Opcode.GETSTATIC && f.owner().asInternalName().equals(serializers)) out.add(f.name().stringValue());
		}
		return out;
	}

	Map<String, String> types() {
		Map<String, String> best = Map.of();
		for (var c : classes.values()) for (var m : c.methods()) if (m.code().isPresent()) {
			var types = types(c, m);
			if (types.size() > best.size()) best = types;
		}
		return best;
	}

	Map<String, String> types(ClassModel c, MethodModel m) {
		var out = new TreeMap<String, String>();
		String name = null, type = null;
		var string = false;
		for (var e : m.code().get()) {
			if (e instanceof ConstantInstruction k && k.constantValue() instanceof String s && (name == null || !string)) {
				name = s;
				string = true;
			}
			if (e instanceof FieldInstruction f && f.type().equalsString(KEY) && !string) name = f.name().stringValue().toLowerCase();
			if (e instanceof FieldInstruction f && f.opcode() == Opcode.GETSTATIC && name == null) name = label(f);
			var entity = made(c, e, 0);
			if (entity != null && type == null) type = entity;
			boolean registers = e instanceof InvokeInstruction i && i.opcode() == Opcode.INVOKESTATIC
				&& i.owner().equals(c.thisClass()) && named(i);
			if (!registers) continue;
			if (name != null && type != null) out.put(name, type);
			name = type = null;
			string = false;
		}
		return out;
	}

	String label(FieldInstruction constant) {
		var owner = constant.owner().asInternalName();
		if (!classes.containsKey(owner) || !parent(owner).equals("java/lang/Enum")) return null;
		String last = null;
		for (var m : classes.get(owner).methods()) if (m.methodName().equalsString("<clinit>")) for (var e : m.code().get()) {
			if (e instanceof ConstantInstruction k && k.constantValue() instanceof String s) last = s;
			if (e instanceof FieldInstruction f && f.opcode() == Opcode.PUTSTATIC && f.name().equals(constant.name())) return last;
		}
		return null;
	}

	static boolean named(InvokeInstruction i) {
		return i.type().stringValue().contains("Ljava/lang/String;") || i.type().stringValue().contains(KEY);
	}

	String made(ClassModel c, CodeElement e, int depth) {
		if (depth > 3) return null;
		if (e instanceof ConstantInstruction.LoadConstantInstruction l && l.constantEntry() instanceof ClassEntry k) return entity(k.asInternalName()) ? k.asInternalName() : null;
		if (e instanceof NewObjectInstruction n) return entity(n.className().asInternalName()) ? n.className().asInternalName() : null;
		if (e instanceof InvokeDynamicInstruction d) for (var a : d.bootstrapArgs()) if (a instanceof DirectMethodHandleDesc h) {
			var owner = h.owner().descriptorString().replaceAll("^L|;$", "");
			if (entity(owner)) return owner;
			return owner.equals(c.thisClass().asInternalName()) ? within(c, h.methodName(), h.lookupDescriptor(), depth) : null;
		}
		if (e instanceof InvokeInstruction i && i.owner().equals(c.thisClass()) && !named(i)) return within(c, i.name().stringValue(), i.type().stringValue(), depth);
		return null;
	}

	String within(ClassModel c, String method, String type, int depth) {
		for (var m : c.methods()) if (m.methodName().equalsString(method) && m.methodType().equalsString(type) && m.code().isPresent()) {
			for (var e : m.code().get()) {
				var entity = made(c, e, depth + 1);
				if (entity != null) return entity;
			}
		}
		return null;
	}
}
