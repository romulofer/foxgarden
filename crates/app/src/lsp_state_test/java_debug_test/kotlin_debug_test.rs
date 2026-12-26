//! Kotlin, debugged through its Java stand-ins.

use super::Session;

pub(super) const KOTLIN_POM: &str = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>com.example</groupId>
  <artifactId>not-the-folder-name</artifactId>
  <version>1.0.0</version>
  <properties>
    <maven.compiler.release>17</maven.compiler.release>
    <kotlin.version>2.0.21</kotlin.version>
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
  </properties>
  <dependencies>
    <dependency>
      <groupId>org.jetbrains.kotlin</groupId>
      <artifactId>kotlin-stdlib</artifactId>
      <version>${kotlin.version}</version>
    </dependency>
  </dependencies>
  <build>
    <plugins>
      <plugin>
        <groupId>org.jetbrains.kotlin</groupId>
        <artifactId>kotlin-maven-plugin</artifactId>
        <version>${kotlin.version}</version>
        <executions>
          <execution>
            <id>compile</id>
            <phase>process-sources</phase>
            <goals><goal>compile</goal></goals>
            <configuration>
              <jvmTarget>17</jvmTarget>
              <sourceDirs>
                <sourceDir>src/main/kotlin</sourceDir>
                <sourceDir>src/main/java</sourceDir>
              </sourceDirs>
            </configuration>
          </execution>
        </executions>
      </plugin>
    </plugins>
  </build>
</project>
"#;

pub(super) const KOTLIN_MAIN: &str = r#"package com.example

data class Order(val id: Int, val name: String)

class Shop(private val orders: List<Order>) {
    fun total(limit: Int): Int {
        var sum = 0
        val big = orders.filter {
            it.id > limit
        }
        for (order in big) {
            sum += order.id
        }
        return sum
    }
}

fun Shop.twice(limit: Int): Int {
    val total = total(limit)
    return Helper.twice(total)
}

fun main() {
    val shop = Shop(listOf(Order(1, "a"), Order(2, "b"), Order(3, "c")))
    println("twice ${shop.twice(1)}")
    val later = object : Runnable {
        override fun run() {
            println("later")
        }
    }
    later.run()
}
"#;

pub(super) const JAVA_HELPER: &str = "package com.example;
public class Helper {
    public static int twice(int n) {
        return n * 2;
    }
}
";

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_debugs_kotlin_and_the_java_it_calls() {
    // In the loop. No tab is a Java file, so the server is started for this.
    let mut session = Session::of_kotlin(11);
    let helper = session.dir.path().join("src/main/java/com/example/Helper.java");
    session.closed = Some((helper.clone(), [(3, fg_core::Breakpoint::default())].into()));
    session.debug_kotlin();

    session.wait_for_pause_at(11);
    assert_eq!(session.names_shown(), ["order", "sum", "big", "limit", "this"].map(str::to_string), "none of the compiler's own");
    for (expression, expected) in [("order.id", "2"), ("order?.name", "\"b\""), ("sum", "0"), ("orders", "Arrays$ArrayList"), ("this.orders", "Arrays$")] {
        let value = session.evaluate(expression).unwrap();
        assert!(value.name == expression && value.value.starts_with(expected), "{value:?}");
    }
    assert!(session.evaluate("order").unwrap().value.contains("Order(id=2, name=b)"));
    // What the pointer asks for.
    for (text, expected) in [("            sum", "sum: 0"), ("sum += order", "order: Order"), ("it.id > limit", "limit: 1")] {
        let shown = session.point_at(text).unwrap();
        assert!(shown.starts_with(expected), "{shown}");
    }
    assert_eq!(session.evaluate("order.nothing").unwrap_err(), fg_i18n::t().debug.only_variables);
    session.watches.push("order.id".to_string());
    assert_eq!(session.watched("order.id").unwrap().value, "2");
    let frame = &session.debug.call_stack()[1];
    assert_eq!((frame.name.as_str(), frame.location.as_ref().unwrap().line), ("MainKt.twice(Shop,int)", 18));
    session.debug.step_over();
    session.wait_for_pause_at(10);
    session.debug.continue_();
    session.wait_for_pause_at(11);
    session.debug.step_out();
    session.wait_for_pause_at(18);
    assert_eq!(session.names_shown(), ["->total()", "this@twice", "limit"].map(str::to_string), "what it returned first");
    session.debug.continue_();

    session.wait("the pause in Java", |s| s.debug.is_paused());
    assert_eq!(session.debug.paused_location().unwrap(), (helper.as_path(), 3));
    assert_eq!(session.debug.call_stack()[1].location.as_ref().unwrap().line, 19);
    session.continue_to_the_end();
    assert!(session.build.output().contains("twice 10"), "{}", session.build.output());
}

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_steps_through_kotlins_inlined_functions_by_the_files_lines() {
    let mut session = Session::of_kotlin(7);
    session.doc.breakpoints.insert(27, fg_core::Breakpoint::default());
    session.debug_kotlin();

    session.wait_for_pause_at(7);
    // Into `filter`'s lambda, once for each order, and out of it.
    for line in [8, 8, 8, 7] {
        session.debug.step_over();
        session.wait_for_pause_at(line);
    }
    session.debug.continue_();
    // In a class without a name, whose file only its own name tells.
    session.wait_for_pause_at(27);
    session.continue_to_the_end();
}

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_steps_into_a_kotlin_function() {
    let mut session = Session::of_kotlin(24);
    session.debug_kotlin();

    session.wait_for_pause_at(24);
    session.debug.step_into();
    session.wait_for_pause_at(18);
    session.debug.step_into();
    session.wait_for_pause_at(6);
    session.continue_to_the_end();
}

/// It pauses at the 0-indexed lines 9, in an object made in a function, and 16,
/// in an inner class.
const KOTLIN_AROUND: &str = r#"package com.example

class Shop(val name: String) {
    private val orders = listOf(4, 5, 6)

    fun sell(limit: Int, sizes: Array<String>) {
        val half = limit / 2
        val later = object : Runnable {
            override fun run() {
                println("$half $limit $name ${sizes.size} ${orders.size}")
            }
        }
        later.run()
    }

    inner class Desk(val left: Int) {
        fun open() = println("$left ${this@Shop.name}")
    }
}

fun main() {
    val shop = Shop("tea")
    shop.sell(6, arrayOf("a", "b"))
    shop.Desk(3).open()
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_finds_kotlins_captured_and_outer_variables() {
    let main = "src/main/kotlin/Main.kt";
    let mut session = Session::open("maven", &[("pom.xml", KOTLIN_POM), (main, KOTLIN_AROUND)], main, 9);
    session.doc.breakpoints.insert(16, fg_core::Breakpoint::default());
    session.debug_kotlin();
    session.wait_for_pause_at(9);
    session.wait_for_variable("this");
    for (text, expected) in [
        ("println(\"$half", "half: 3"),
        ("$half $limit", "limit: 6"),
        ("$limit $name", "name: \"tea\""),
        ("${sizes.size", "size: 2"),
        ("${orders.size", "size: 3"),
    ] {
        assert_eq!(session.point_at(text).as_deref(), Some(expected), "{text}");
    }
    session.debug.continue_();
    session.wait_for_pause_at(16);
    session.wait_for_variable("this");
    assert_eq!(session.point_at("$left").as_deref(), Some("left: 3"));
    assert_eq!(session.point_at("this@Shop.name").as_deref(), Some("name: \"tea\""));
    session.continue_to_the_end();
}

/// It pauses at the 0-indexed lines 10, in a lambda compiled into its function,
/// 13, in one that became a function of its own, 17, in one with a `this`, 24, in
/// an object, 30, in a function of the file, and 34, in the companion's class.
const KOTLIN_STATIC: &str = r#"package com.example

var total = 3

class Shop(val name: String) {
    companion object { var count = 5 }

    fun sell(sizes: List<Int>) {
        var sum = 0
        sizes.forEach {
            sum += it
        }
        val later = Runnable {
            sum += name.length
        }
        later.run()
        "tea".apply {
            println(this + length)
        }
    }
}

object Config {
    var port = 80
    fun show() = println(port)
}

fun main() {
    val shop = Shop("tea")
    shop.sell(listOf(1, 2))
    println(total)
    Config.show()
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_finds_kotlins_static_and_shared_variables_and_a_lambdas_this() {
    let main = "src/main/kotlin/Main.kt";
    let mut session = Session::open("maven", &[("pom.xml", KOTLIN_POM), (main, KOTLIN_STATIC)], main, 10);
    for line in [13, 17, 24, 30] {
        session.doc.breakpoints.insert(line, fg_core::Breakpoint::default());
    }
    session.debug_kotlin();
    session.wait_for_pause_at(10);
    session.wait_for_variable("this");
    assert_eq!(session.point_at("            sum").as_deref(), Some("sum: 0"));
    assert_eq!(session.point_at("var count").as_deref(), Some("count: 5"));
    let shop = session.debug.variables().iter().flat_map(|group| &group.variables).find(|variable| variable.name == "this").unwrap().clone();
    let fields: Vec<String> = session.children_of(&shop).into_iter().map(|field| field.name).collect();
    assert_eq!(fields, ["name"], "static fields are listed for the pointer alone");
    session.debug.continue_();
    session.wait_for_pause_at(10);
    session.debug.continue_();

    session.wait_for_pause_at(13);
    session.wait_for_variable("sum");
    assert_eq!(session.point_at("Runnable {\n            sum").as_deref(), Some("sum: 3"));
    assert_eq!(session.point_at("sum += name").as_deref(), Some("name: \"tea\""));
    session.debug.continue_();

    session.wait_for_pause_at(17);
    session.wait_for_variable("this");
    assert_eq!(session.point_at("println(this").as_deref(), Some("this: \"tea\""));
    assert_eq!(session.point_at("this + length"), None, "it may be of either");
    session.debug.continue_();

    session.wait_for_pause_at(30);
    assert_eq!(session.point_at("println(total").as_deref(), Some("total: 3"));
    session.debug.continue_();

    session.wait_for_pause_at(24);
    session.wait_for_variable("this");
    assert_eq!(session.point_at("println(port").as_deref(), Some("port: 80"));
    session.continue_to_the_end();
}
