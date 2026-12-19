use nject::{Iterable, init, inject, injectable, module, provider};

#[test]
fn provide_with_type_providable_by_root_should_be_providable_by_scope() {
    // Given
    #[provider]
    #[provide(i32, 123)]
    #[scope(i32)]
    struct Root;

    let scope = Root.scope();
    // When
    let value = scope.provide::<i32>();
    // Then
    assert_eq!(value, Root.provide());
}

#[test]
fn provide_with_type_providable_by_root_import_should_be_providable_by_scope() {
    // Given
    #[injectable]
    #[module]
    #[export(i32, 456)]
    struct TestModule;

    #[injectable]
    #[provider]
    #[scope(i32)]
    struct Root(#[import] TestModule);

    #[injectable]
    #[derive(PartialEq, Debug)]
    struct ScopeDep<'a>(&'a i32);

    let root: Root = init!();
    let scope = root.scope();
    // When
    let scope_dep = scope.provide::<ScopeDep>();
    let value = scope.provide::<i32>();
    // Then
    assert_eq!(scope_dep, ScopeDep(&456));
    assert_eq!(value, 456);
}

#[test]
fn provide_with_scope_type_providable_by_root_should_expose_a_ref_to_the_type_in_scope() {
    // Given
    #[provider]
    #[provide(i32, 123)]
    #[scope(i32)]
    struct Root;

    let scope = Root.scope();
    // When
    let value = scope.provide::<&i32>();
    // Then
    assert_eq!(*value, Root.provide());
}

#[test]
fn provide_with_imported_scoped_module_type_providable_by_root_should_scope_module() {
    // Given
    #[module]
    #[injectable]
    struct Module(#[export] Integer);

    #[provider]
    #[scope(#[import] Module)]
    struct Root;

    let scope = Root.scope();
    // When
    let value = scope.provide::<&Integer>();
    // Then
    assert_eq!(value, &Integer(123));
}

#[test]
fn provide_with_scoped_dyn_type_should_give_corresponding_value() {
    // Given
    #[provider]
    #[scope(#[provide(dyn IntegerOwner)] Integer)]
    struct Root;

    let scope = Root.scope();
    // When
    let value = scope.provide::<&dyn IntegerOwner>();
    // Then
    assert_eq!(value.value(), 123);
}

#[test]
fn provide_with_scoped_dyn_type_and_auto_trait_should_give_corresponding_value() {
    // Given
    #[provider]
    #[scope(#[provide(dyn IntegerOwner + Send)] Integer)]
    struct Root;

    let scope = Root.scope();
    // When
    let value = scope.provide::<&(dyn IntegerOwner + Send)>();
    // Then
    assert_eq!(value.value(), 123);
}

#[test]
fn provide_with_scoped_type_should_give_corresponding_value() {
    // Given
    #[derive(PartialEq, Debug)]
    #[inject(Self(123))]
    struct ScopedDep(i32);

    #[derive(PartialEq, Debug)]
    #[inject(Self(456))]
    struct RootDep(i32);

    #[derive(PartialEq, Debug)]
    #[injectable]
    struct ScopedValue<'a>(&'a RootDep, &'a ScopedDep);

    #[provider]
    #[injectable]
    #[scope(ScopedDep)]
    struct Root(#[provide] RootDep);

    let root: Root = init!();
    let scope = root.scope();
    // When
    let value = scope.provide::<ScopedValue>();
    // Then
    assert_eq!(value, ScopedValue(&root.0, &scope.0));
}

#[test]
fn provide_with_lifetime_on_scoped_type_should_give_corresponding_value() {
    // Given
    #[derive(PartialEq, Debug)]
    #[inject(Self(&123))]
    struct ScopedDep<'a>(&'a i32);

    #[derive(PartialEq, Debug)]
    #[inject(Self(456))]
    struct RootDep(i32);

    #[derive(PartialEq, Debug)]
    #[injectable]
    struct ScopedValue<'a>(&'a RootDep, &'a ScopedDep<'a>);

    #[provider]
    #[injectable]
    #[scope(ScopedDep<'scope>)]
    struct Root(#[provide] RootDep);

    let root: Root = init!();
    let scope = root.scope();
    // When
    let value = scope.provide::<ScopedValue>();
    // Then
    assert_eq!(value, ScopedValue(&root.0, &scope.0));
}

#[test]
fn provide_with_generic_root_should_give_corresponding_value() {
    // Given
    #[inject(Self(&123))]
    struct ScopedDep<'a>(&'a i32);

    struct RootDep(i32);
    impl IntegerOwner for RootDep {
        fn value(&self) -> i32 {
            self.0
        }
    }

    #[injectable]
    struct ScopedValue<'a>(&'a dyn IntegerOwner, &'a ScopedDep<'a>);

    #[provider]
    #[injectable]
    #[scope(ScopedDep<'scope>)]
    struct Root<'a, T: IntegerOwner>(#[provide(dyn IntegerOwner)] &'a T);

    let root = Root(&RootDep(456));
    let scope = root.scope();
    // When
    let value = scope.provide::<ScopedValue>();
    // Then
    assert_eq!(value.0.value(), 456);
    assert_eq!(value.1.0, &123);
}

#[test]
fn provide_with_arg_attr_on_scope_type_should_request_value_as_scope_args() {
    // Given
    #[injectable]
    #[derive(PartialEq, Debug)]
    struct ScopeDep<'a>(&'a Integer, &'a i32);

    #[provider]
    #[scope(#[arg] Integer)]
    #[scope(#[arg] &'scope i32)]
    struct Root;

    let scope = Root.scope(Integer(1), &2);
    // When
    let value = scope.provide::<ScopeDep>();
    // Then
    assert_eq!(value, ScopeDep(&Integer(1), &2));
}

#[test]
fn provide_with_named_scope_should_use_corresponding_scope() {
    // Given
    #[injectable]
    #[derive(PartialEq, Debug)]
    struct ScopeDep<'a>(&'a Integer, &'a i32, &'a str);

    #[provider]
    #[provide(&'prov i32, &2)]
    #[scope(#[arg] &'scope f32)]
    #[scope(b: Integer)]
    #[scope(b: #[arg] &'scope str)]
    struct Root;

    let scope = Root.b_scope("V1");
    // When
    let value = scope.provide::<ScopeDep>();
    // Then
    assert_eq!(value, ScopeDep(&Integer(123), &2, "V1"));
}

trait IntegerOwner {
    fn value(&self) -> i32;
}

#[inject(Self(123))]
#[derive(Debug, PartialEq)]
struct Integer(i32);

impl IntegerOwner for Integer {
    fn value(&self) -> i32 {
        self.0
    }
}

#[test]
fn scope_with_imported_module_iterable_should_iterate_exports() {
    // Given
    #[injectable]
    #[module]
    #[export(&'prov dyn IntegerOwner, &self.0)]
    #[export(&'prov dyn IntegerOwner, &self.1)]
    struct ScopeIterModule(#[inject(Integer(1))] Integer, #[inject(Integer(2))] Integer);

    #[injectable]
    #[provider]
    #[scope(#[import] ScopeIterModule)]
    struct Root;

    let root: Root = init!();
    let scope = root.scope();
    // When
    let values: Vec<i32> = scope
        .iter::<&dyn IntegerOwner>()
        .map(|o| o.value())
        .collect();
    // Then
    assert_eq!(values, vec![1, 2]);
}

#[test]
fn scope_with_root_and_scope_modules_exporting_same_type_should_iterate_all() {
    // Given: Root imports ModuleA, Scope imports ModuleB, both export &dyn IntegerOwner
    #[injectable]
    #[module]
    #[export(&'prov dyn IntegerOwner, &self.0)]
    struct RootIterModule(#[inject(Integer(10))] Integer);

    #[injectable]
    #[module]
    #[export(&'prov dyn IntegerOwner, &self.0)]
    struct ScopeOnlyIterModule(#[inject(Integer(20))] Integer);

    #[injectable]
    #[provider]
    #[scope(#[import] ScopeOnlyIterModule)]
    struct IterRoot(#[import] RootIterModule);

    let root: IterRoot = init!();
    let scope = root.scope();
    // When
    let values: Vec<i32> = scope
        .iter::<&dyn IntegerOwner>()
        .map(|o| o.value())
        .collect();
    // Then
    assert_eq!(values, vec![10, 20]);
}

#[test]
fn scope_importing_module_exporting_self_ref_should_work() {
    #[injectable]
    #[module]
    #[export(&'prov Self, self)]
    #[export(u8, self.0)]
    struct SelfRefScopeModule(#[inject(42)] u8);

    #[injectable]
    #[provider]
    #[scope(#[import] SelfRefScopeModule)]
    struct Root;

    let root: Root = init!();
    let scope = root.scope();
    assert_eq!(scope.provide::<u8>(), 42);
    assert_eq!(scope.provide::<&SelfRefScopeModule>().0, 42);
}

#[test]
fn provide_on_struct_using_self_should_use_the_root_in_scopes() {
    // Given
    #[injectable]
    struct Facade<'a> {
        root: &'a Root,
        value: &'a i32,
    }

    #[provider]
    #[provide(&'prov Root, self)]
    #[provide(&'prov i32, &self.value)]
    #[scope(#[arg] &'scope str)]
    #[scope(other: Integer)]
    struct Root {
        value: i32,
    }

    let root = Root { value: 42 };
    let scope = root.scope("request");
    let other_scope = root.other_scope();
    // When
    let root_facade = root.provide::<Facade>();
    let scope_facade = scope.provide::<Facade>();
    let other_scope_facade = other_scope.provide::<Facade>();
    // Then
    for facade in [root_facade, scope_facade, other_scope_facade] {
        assert!(core::ptr::eq(facade.root, &root));
        assert!(core::ptr::eq(facade.value, &root.value));
    }
}

#[test]
fn provide_on_struct_using_root_methods_should_use_the_root_in_scopes() {
    // Given
    trait Describe {
        fn describe(&self) -> String;
    }

    fn describe_generic<T: Describe>(value: &T) -> String {
        value.describe()
    }

    // Methods are found through the scope's deref. Where the type is inferred from `self` (ex:
    // `self.clone()`, `describe_generic(self)`), it is the scope's: `Self` names the root's.
    #[derive(Clone, Debug, PartialEq)]
    #[provider]
    #[provide(Root, Self::clone(self))]
    #[provide(i32, self.doubled())]
    #[provide(String, describe_generic::<Self>(self))]
    #[provide(usize, <Self as Describe>::describe(self).len())]
    #[provide(Option<String>, Some(self.describe()))]
    #[scope(#[arg] &'scope str)]
    struct Root(i32);

    impl Root {
        fn doubled(&self) -> i32 {
            self.0 * 2
        }
    }

    impl Describe for Root {
        fn describe(&self) -> String {
            format!("root {}", self.0)
        }
    }

    let root = Root(21);
    let scope = root.scope("request");
    // When
    let values = (
        scope.provide::<Root>(),
        scope.provide::<i32>(),
        scope.provide::<String>(),
        scope.provide::<usize>(),
        scope.provide::<Option<String>>(),
    );
    // Then
    assert_eq!(
        values,
        (
            Root(21),
            42,
            "root 21".to_owned(),
            7,
            Some("root 21".to_owned())
        )
    );
}

#[test]
fn provide_on_struct_using_self_type_should_use_the_root_type_in_scopes() {
    // Given
    #[provider]
    #[provide(&'prov str, Self::NAME)]
    #[provide(&'prov Self, self)]
    #[provide(Option<&'prov Self>, Some(self))]
    #[provide(Self, |root: &'prov Self| Self { value: root.value + 1 })]
    #[scope(Integer)]
    struct Root {
        value: i32,
    }

    impl Root {
        const NAME: &'static str = "root";
    }

    let root = Root { value: 1 };
    let scope = root.scope();
    // When
    let name = scope.provide::<&str>();
    let provided_ref = scope.provide::<&Root>();
    let provided_option = scope.provide::<Option<&Root>>();
    let provided_value = scope.provide::<Root>();
    // Then
    assert_eq!(name, "root");
    assert!(core::ptr::eq(provided_ref, &root));
    assert!(core::ptr::eq(provided_option.unwrap(), &root));
    assert_eq!(provided_value.value, 2);
}

#[test]
fn provide_on_struct_using_self_in_generic_root_should_use_the_root_in_scopes() {
    // Given
    #[provider]
    #[provide(i32, self.0.value())]
    #[provide(&'prov Self, self)]
    #[provide(Self, Self(self.0))]
    #[provide(&'prov str, <Self as Named>::NAME)]
    #[scope(#[arg] &'scope u8)]
    struct Root<'a, T: IntegerOwner>(&'a T);

    trait Named {
        const NAME: &'static str;
    }

    impl<T: IntegerOwner> Named for Root<'_, T> {
        const NAME: &'static str = "root";
    }

    let root = Root(&Integer(7));
    let scope = root.scope(&1);
    // When
    let value = scope.provide::<i32>();
    let provided_root = scope.provide::<&Root<Integer>>();
    let provided_value = scope.provide::<Root<Integer>>();
    let provided_scope = scope.provide::<&RootScope<Integer>>();
    let name = scope.provide::<&str>();
    // Then
    assert_eq!(value, 7);
    assert!(core::ptr::eq(provided_root, &root));
    assert!(core::ptr::eq(provided_value.0, root.0));
    assert!(core::ptr::eq(provided_scope, &scope));
    assert_eq!(name, "root");
}

#[test]
fn provide_on_struct_iterating_self_should_iterate_the_scope_exports_in_scopes() {
    // Given
    #[injectable]
    #[module]
    #[export(&'prov dyn IntegerOwner, &self.0)]
    struct RootCountModule(#[inject(Integer(10))] Integer);

    #[injectable]
    #[module]
    #[export(&'prov dyn IntegerOwner, &self.0)]
    struct ScopeCountModule(#[inject(Integer(20))] Integer);

    #[injectable]
    #[provider]
    #[provide(Vec<i32>, self.iter::<&dyn IntegerOwner>().map(|o| o.value()).collect())]
    #[scope(#[import] ScopeCountModule)]
    struct CountRoot(#[import] RootCountModule);

    let root: CountRoot = init!();
    let scope = root.scope();
    // When
    let root_values = root.provide::<Vec<i32>>();
    let scope_values = scope.provide::<Vec<i32>>();
    // Then
    assert_eq!(root_values, vec![10]);
    assert_eq!(scope_values, vec![10, 20]);
}

#[test]
fn provide_on_struct_calling_self_provide_should_resolve_with_the_scope() {
    // Given
    #[provider]
    #[provide(String, format!("{}:{}", self.prefix, self.provide::<&str>()))]
    #[provide(Option<String>, { let name: &str = self.provide(); Some(name.to_owned()) })]
    #[scope(#[arg] &'scope str)]
    struct Root {
        prefix: &'static str,
    }

    // Provided by the root only: the scope provides its own `&str`, its arg.
    impl<'prov> nject::Provider<'prov, &'prov str> for Root {
        fn provide(&'prov self) -> &'prov str {
            "root"
        }
    }

    let root = Root { prefix: "user" };
    let scope = root.scope("request");
    // When
    let root_values = (root.provide::<String>(), root.provide::<Option<String>>());
    let scope_values = (scope.provide::<String>(), scope.provide::<Option<String>>());
    // Then
    assert_eq!(
        root_values,
        ("user:root".to_owned(), Some("root".to_owned()))
    );
    assert_eq!(
        scope_values,
        ("user:request".to_owned(), Some("request".to_owned()))
    );
}

#[test]
fn provide_on_struct_with_factory_should_resolve_inputs_with_the_scope() {
    // Given
    #[provider]
    #[provide(String, |name: &str| format!("{}:{name}", self.prefix))]
    #[scope(#[arg] &'scope str)]
    struct Root {
        prefix: &'static str,
    }

    // Provided by the root only: the scope provides its own `&str`, its arg.
    impl<'prov> nject::Provider<'prov, &'prov str> for Root {
        fn provide(&'prov self) -> &'prov str {
            "root"
        }
    }

    let root = Root { prefix: "user" };
    let scope = root.scope("request");
    // When
    let root_value = root.provide::<String>();
    let scope_value = scope.provide::<String>();
    // Then
    assert_eq!(root_value, "user:root");
    assert_eq!(scope_value, "user:request");
}

#[test]
fn provide_on_struct_with_factory_borrowing_a_param_of_a_generic_root_should_work_in_scopes() {
    // Given
    struct Wrapper<T>(T);

    #[provider]
    #[provide(String, |wrapper: &Wrapper<T>| format!("{}:{}", wrapper.0, self.1))]
    #[scope(#[arg] &'scope str)]
    struct Root<T: std::fmt::Display>(#[provide] Wrapper<T>, &'static str);

    let root = Root(Wrapper(7), "user");
    let scope = root.scope("request");
    // When
    let values = (root.provide::<String>(), scope.provide::<String>());
    // Then
    assert_eq!(values, ("7:user".to_owned(), "7:user".to_owned()));
}

mod describe {
    pub fn value(value: i32) -> String {
        format!("value {value}")
    }
}

#[test]
// The `self::` path is tested: it must stay a path in scopes.
#[allow(unused_qualifications)]
fn provide_on_struct_using_self_in_paths_closures_and_macros_should_use_the_root_in_scopes() {
    // Given
    #[provider]
    #[provide(String, self::describe::value(self.value))]
    #[provide(i32, Some(1).map(|one| self.value + one).unwrap())]
    #[provide(Option<String>, Some(format!("{}", self.value)))]
    #[provide(usize, self.iter.len())]
    #[scope(#[arg] &'scope str)]
    struct Root {
        value: i32,
        // Named as a method of the provider: still a field.
        iter: Vec<u8>,
    }

    let root = Root {
        value: 1,
        iter: vec![1, 2],
    };
    let scope = root.scope("request");
    // When
    let values = (
        scope.provide::<String>(),
        scope.provide::<i32>(),
        scope.provide::<Option<String>>(),
        scope.provide::<usize>(),
    );
    // Then
    assert_eq!(values, ("value 1".to_owned(), 2, Some("1".to_owned()), 2));
}

macro_rules! scoped_provider {
    ($name:ident) => {
        #[provider]
        #[provide(&'prov i32, &self.value)]
        #[provide(&'prov $name, self)]
        #[scope(#[arg] &'scope str)]
        struct $name {
            value: i32,
        }
    };
}

#[test]
fn provide_on_struct_using_self_in_macro_generated_provider_should_use_the_root_in_scopes() {
    // Given
    scoped_provider!(MacroRoot);

    let root = MacroRoot { value: 3 };
    let scope = root.scope("request");
    // When
    let value = scope.provide::<&i32>();
    let provided_root = scope.provide::<&MacroRoot>();
    // Then
    assert_eq!(*value, 3);
    assert!(core::ptr::eq(provided_root, &root));
}

#[test]
fn provide_on_struct_passing_self_as_a_provider_should_resolve_with_the_scope() {
    // Given
    #[injectable]
    #[module]
    #[export(&'prov dyn IntegerOwner, &self.0)]
    struct RootValueModule(#[inject(Integer(10))] Integer);

    #[injectable]
    #[module]
    #[export(&'prov dyn IntegerOwner, &self.0)]
    struct ScopeValueModule(#[inject(Integer(20))] Integer);

    fn sum_values<'prov>(provider: &'prov impl Iterable<'prov, &'prov dyn IntegerOwner>) -> i32 {
        provider.iter().map(|o| o.value()).sum()
    }

    trait ValueSum<'prov> {
        fn value_sum(&'prov self) -> i32;
    }

    impl<'prov, P: Iterable<'prov, &'prov dyn IntegerOwner>> ValueSum<'prov> for P {
        fn value_sum(&'prov self) -> i32 {
            sum_values(self)
        }
    }

    #[injectable]
    #[provider]
    #[provide(i32, sum_values(self))]
    #[provide(i64, i64::from(self.value_sum()))]
    #[provide(usize, Iterable::<&dyn IntegerOwner>::iter(self).count())]
    #[provide(Vec<i32>, { let provider = self; provider.iter::<&dyn IntegerOwner>().map(|o| o.value()).collect() })]
    #[scope(#[import] ScopeValueModule)]
    struct Root(#[import] RootValueModule);

    let root: Root = init!();
    let scope = root.scope();
    // When
    let root_values = (
        root.provide::<i32>(),
        root.provide::<i64>(),
        root.provide::<usize>(),
        root.provide::<Vec<i32>>(),
    );
    let scope_values = (
        scope.provide::<i32>(),
        scope.provide::<i64>(),
        scope.provide::<usize>(),
        scope.provide::<Vec<i32>>(),
    );
    // Then
    assert_eq!(root_values, (10, 10, 1, vec![10]));
    assert_eq!(scope_values, (30, 30, 2, vec![10, 20]));
}

#[test]
fn provide_on_struct_accessing_tuple_fields_should_use_the_root_fields_in_scopes() {
    // Given
    #[provider]
    #[provide(i64, i64::from(self.0))]
    #[provide(Option<i32>, Some(self.0 + 1))]
    #[scope(#[arg] i32)]
    struct Root(i32);

    let root = Root(1);
    // The scope's own field `0`, also an `i32`.
    let scope = root.scope(2);
    // When
    let values = (
        scope.provide::<i64>(),
        scope.provide::<Option<i32>>(),
        *scope.provide::<&i32>(),
    );
    // Then
    assert_eq!(values, (1, Some(2), 2));
}

#[test]
fn provide_on_struct_with_nested_items_should_keep_their_self_in_scopes() {
    // Given
    #[provider]
    #[provide(i32, {
        struct Counter(i32);
        impl Counter {
            fn next(&self) -> Self {
                Self(self.0 + 1)
            }
        }
        Counter(self.0).next().0
    })]
    #[scope(#[arg] &'scope str)]
    struct Root(i32);

    let root = Root(1);
    let scope = root.scope("request");
    // When
    let value = scope.provide::<i32>();
    // Then
    assert_eq!(value, 2);
}

#[test]
fn scope_should_deref_to_its_provider() {
    // Given
    #[provider]
    #[scope(#[arg] &'scope str)]
    struct Root {
        value: i32,
    }

    impl Root {
        fn doubled(&self) -> i32 {
            self.value * 2
        }
    }

    let root = Root { value: 21 };
    let scope = root.scope("request");
    // When
    let provider: &Root = &scope;
    // Then
    assert!(core::ptr::eq(provider, &root));
    assert_eq!(scope.value, 21);
    assert_eq!(scope.doubled(), 42);
    // The scope's own fields come first.
    assert_eq!(scope.0, "request");
}

#[test]
fn scope_should_provide_itself() {
    // Given
    #[injectable]
    struct Handler<'a> {
        scope: &'a RootScope<'a>,
        root: &'a Root,
    }

    #[provider]
    #[provide(&'prov Self, self)]
    #[scope(#[arg] &'scope str)]
    #[scope(other: Integer)]
    struct Root;

    let root = Root;
    let scope = root.scope("request");
    let other_scope = root.other_scope();
    // When
    let handler = scope.provide::<Handler>();
    let provided_other_scope = other_scope.provide::<&RootOtherScope>();
    // Then
    assert!(core::ptr::eq(handler.scope, &scope));
    assert!(core::ptr::eq(handler.root, &root));
    assert!(core::ptr::eq(provided_other_scope, &other_scope));
}

#[test]
fn provide_attr_with_an_input_only_given_by_the_scope_should_be_provided_by_the_scope() {
    // Given
    #[provider]
    #[provide(String, |value: &u8| value.to_string())]
    #[scope(#[arg] u8)]
    struct Provider;
    // When
    let value = Provider.scope(42).provide::<String>();
    // Then
    assert_eq!(value, "42");
}

#[test]
fn raw_identifier_named_scope_and_nested_items_in_scoped_provide_attr_should_compile() {
    // Given
    #[provider]
    #[provide(u8, 10)]
    // The input has the name of the variable holding the provider in the scope.
    #[provide(u16, |__nject_provider: u8| {
        // The nested items have their own `Self`, even after a const generic default.
        struct Helper<const N: usize = { 1 }> {
            x: Option<Box<Self>>,
        }
        #[allow(dead_code)]
        union U {
            a: u8,
        }
        impl U {
            fn make(v: u8) -> Self {
                Self { a: v }
            }
        }
        mod inner {
            #[allow(unused_qualifications)]
            pub fn offset() -> u8 {
                self::one()
            }
            fn one() -> u8 {
                1
            }
        }
        let h = Helper::<1> { x: None };
        let _: Option<Box<Helper<1>>> = h.x;
        let _ = U::make(self.0);
        u16::from(__nject_provider) + u16::from(self.0) + u16::from(inner::offset())
    })]
    #[scope(r#type: #[arg] u32)]
    struct Root(u8);
    let root = Root(5);
    let scope = root.type_scope(99);
    // When
    let values = (
        root.provide::<u16>(),
        scope.provide::<u16>(),
        *scope.provide::<&u32>(),
    );
    // Then
    assert_eq!(values, (16, 16, 99));
    let _: &RootTypeScope = &scope;
}

#[test]
fn scoped_provide_attr_calling_union_should_read_the_provider_field() {
    // Given
    use std::collections::BTreeSet;
    // `union` is a method here, not a nested item: `self.0` is still the provider's field.
    #[provider]
    #[provide(Vec<u8>, |extra: &BTreeSet<u8>| extra.union(&self.0).copied().collect())]
    #[provide(usize, { let union = self.0.len(); union + 1 })]
    #[scope(#[arg] BTreeSet<u8>)]
    struct Root(BTreeSet<u8>);
    let root = Root(BTreeSet::from([1, 2]));
    let scope = root.scope(BTreeSet::from([3]));
    // When
    let values = (scope.provide::<Vec<u8>>(), scope.provide::<usize>());
    // Then
    assert_eq!(values, (vec![1, 2, 3], 3));
}

#[test]
fn scope_args_should_reborrow_mutable_references_and_shorten_shared_ones() {
    // Given
    use core::cell::Cell;
    #[injectable]
    struct Service<'a>(&'a str, &'a u8);
    // Invariant in `'scope`: `&'scope str` can't be shortened by subtyping the scope.
    #[provider]
    #[scope(#[arg] &'scope str)]
    #[scope(#[arg] u8)]
    #[scope(#[arg] Cell<&'scope ()>)]
    #[scope(#[arg] &'scope mut u32)]
    #[scope(#[arg] #[provide(Option<&i8>, |x| Some(x))] i8)]
    struct Provider;
    fn from_invariant_scope<'s, 'p>(scope: &'p ProviderScope<'s>) -> Service<'p> {
        scope.provide()
    }
    let text = String::from("abc");
    let mut word = 9u32;
    let scope = Provider.scope(&text, 11, Cell::new(&()), &mut word, 5);
    // When
    let service = from_invariant_scope(&scope);
    let values = (
        *scope.provide::<&u32>(),
        scope.provide::<Option<&i8>>().copied(),
    );
    // Then
    assert_eq!((service.0, *service.1), ("abc", 11));
    assert_eq!(values, (9, Some(5)));
}

#[test]
fn scope_provides_should_win_over_the_provider_ones_which_win_over_exports() {
    // Given
    #[injectable]
    #[module]
    #[export(u16, 1)]
    struct OverriddenScopeModule;
    #[injectable]
    #[provider]
    #[provide(u8, 1)]
    #[provide(u16, 2)]
    #[scope(#[import] OverriddenScopeModule)]
    #[scope(#[arg] #[provide(u8, |x| *x)] u8)]
    struct Root;
    let root: Root = init!();
    let scope = root.scope(3);
    // When
    let bytes = (root.provide::<u8>(), scope.provide::<u8>());
    let shorts = scope.iter::<u16>().collect::<Vec<_>>();
    // Then
    assert_eq!(bytes, (1, 3));
    assert_eq!(scope.iter::<u8>().collect::<Vec<_>>(), vec![1, 3]);
    assert_eq!(scope.provide::<u16>(), 2);
    assert_eq!(shorts, vec![1, 2]);
}

#[test]
fn scope_args_of_different_types_of_the_same_name_should_be_provided_by_the_scope() {
    // Given
    mod db {
        pub struct Config(pub u8);
    }
    mod http {
        pub struct Config(pub u8);
    }
    #[injectable]
    #[provider]
    #[scope(#[arg] db::Config)]
    #[scope(#[arg] http::Config)]
    struct Root;
    let root: Root = init!();
    let scope = root.scope(db::Config(1), http::Config(2));
    // When
    let configs = (
        scope.provide::<&db::Config>().0,
        scope.provide::<&http::Config>().0,
    );
    // Then
    assert_eq!(configs, (1, 2));
}

#[test]
fn scope_field_with_a_bare_provide_attr_should_give_its_reference_once() {
    // Given
    #[injectable]
    struct BareDep(#[inject(1)] u8);
    #[injectable]
    #[provider]
    #[scope(#[provide] BareDep)]
    struct Root;
    let root: Root = init!();
    let scope = root.scope();
    // When
    let values = scope.iter::<&BareDep>().map(|d| d.0).collect::<Vec<_>>();
    // Then
    assert_eq!(values, vec![1]);
}

#[test]
fn scope_fields_with_a_factory_should_be_created_with_it() {
    // Given
    struct Config(u8);
    struct Work(u8);
    #[injectable]
    struct Label(#[inject(String::from("injected"))] String);
    // Keeps the unit of work for the scope's lifetime.
    #[injectable]
    struct Handler<'a>(&'a Work);
    #[module]
    struct HandlerModule<'a> {
        #[export]
        handler: Handler<'a>,
    }
    // A factory gets what the provider gives, and the fields before it that are shared
    // references of the same type: an input naming `'scope` gets the arg, which only the scope
    // holds.
    #[provider]
    #[scope(#[inject(|config: &Config| Label(format!("config {}", config.0)))] Label)]
    #[scope(work: #[arg] &'scope Work)]
    #[scope(work: #[inject(|work: &'scope Work| Handler(work))] Handler<'scope>)]
    #[scope(module: #[arg] &'scope Work)]
    #[scope(module: #[import] #[inject(|work: &'scope Work| HandlerModule { handler: Handler(work) })] HandlerModule<'scope>)]
    struct Provider(#[provide] Config);
    let provider = Provider(Config(3));
    let work = Work(5);
    // When
    let scope = provider.scope();
    let work_scope = provider.work_scope(&work);
    let module_scope = provider.module_scope(&work);
    let handlers = [
        work_scope.provide::<&Handler>().0,
        module_scope.provide::<&Handler>().0,
    ];
    // Then
    assert_eq!(scope.provide::<&Label>().0, "config 3");
    assert_eq!(handlers.map(|w| w.0), [5, 5]);
    assert!(handlers.iter().all(|w| core::ptr::eq(*w, &work)));
}

#[test]
fn scope_field_factory_inputs_with_elided_lifetimes_should_get_the_fields_before_them() {
    // Given
    struct Work(u8);
    struct Session(u8);
    // Elided lifetimes are the scope's: `&Work` and `&'_ Work` are `&'scope Work`.
    #[provider]
    #[scope(#[arg] &'scope Work)]
    #[scope(#[inject(|work: &Work| Session(work.0))] Session)]
    struct Provider;
    #[provider]
    #[scope(#[arg] &'scope Work)]
    #[scope(#[inject(|work: &'_ Work| Session(work.0 + 1))] Session)]
    struct Placeholder;
    let work = Work(5);
    // When
    let (scope, placeholder_scope) = (Provider.scope(&work), Placeholder.scope(&work));
    // Then
    assert_eq!(
        (
            scope.provide::<&Session>().0,
            placeholder_scope.provide::<&Session>().0
        ),
        (5, 6)
    );
}

#[test]
fn scope_field_factories_should_create_a_value_for_each_scope() {
    // Given
    use std::sync::atomic::{AtomicU8, Ordering};
    static NEXT: AtomicU8 = AtomicU8::new(0);
    struct Session(u8);
    #[provider]
    #[scope(#[inject(Session(NEXT.fetch_add(1, Ordering::SeqCst)))] Session)]
    struct Provider;
    // When
    let (first, second) = (Provider.scope(), Provider.scope());
    // Then
    assert_eq!(
        (
            first.provide::<&Session>().0,
            second.provide::<&Session>().0
        ),
        (0, 1)
    );
}
