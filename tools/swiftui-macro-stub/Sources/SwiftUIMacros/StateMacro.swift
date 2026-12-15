import SwiftCompilerPlugin
import SwiftSyntax
import SwiftSyntaxMacros

/// Minimal Linux stand-in for SwiftUI's StateMacro (the real plugin is a
/// Mach-O dylib that cannot run here). Implements the classic
/// property-wrapper storage pattern: a backing `_name` storage peer of type
/// `State<Value>`, a `$name` projected binding peer, plus get/set accessors
/// forwarding to the backing storage.
public struct StateMacro: PeerMacro, AccessorMacro {
    public static func expansion(
        of node: AttributeSyntax,
        providingAccessorsOf declaration: some DeclSyntaxProtocol,
        in context: some MacroExpansionContext
    ) throws -> [AccessorDeclSyntax] {
        let name = try bindingName(declaration)
        return [
            """
            get { _\(raw: name).wrappedValue }
            """,
            """
            nonmutating set { _\(raw: name).wrappedValue = newValue }
            """,
        ]
    }

    public static func expansion(
        of node: AttributeSyntax,
        providingPeersOf declaration: some DeclSyntaxProtocol,
        in context: some MacroExpansionContext
    ) throws -> [DeclSyntax] {
        guard let variableDecl = declaration.as(VariableDeclSyntax.self) else {
            throw MacroExpansionErrorMessage("@State can only be applied to properties")
        }
        let name = try bindingName(declaration)
        let binding = variableDecl.bindings.first!
        let modifiers = variableDecl.modifiers.trimmedDescription
        let typeText = binding.typeAnnotation?.type.trimmedDescription
        let initializer = binding.initializer?.value.trimmed
        /* Declaration of the backing storage, everything after `var _name`. */
        let storageDecl: String
        if let typeText {
            let valueExpr: String?
            if let initializer {
                valueExpr = initializer.description
            } else if typeText.hasSuffix("?") || typeText.hasPrefix("Optional<") {
                valueExpr = "nil"
            } else if typeText == "Bool" {
                valueExpr = "false"
            } else if typeText == "Int" || typeText == "Double" || typeText == "Float" || typeText == "CGFloat" {
                valueExpr = "0"
            } else if typeText == "String" {
                valueExpr = "\"\""
            } else {
                valueExpr = nil
            }
            if let valueExpr {
                storageDecl = " = State<\(typeText)>(wrappedValue: \(valueExpr))"
            } else {
                /*
                 * Declared without an initial value: leave the backing storage
                 * as a plain declaration and let the type's own `init` assign
                 * `_name = State(initialValue: ...)`, the same shape SwiftUI's
                 * macro produces, rather than inventing a value here.
                 */
                storageDecl = ": State<\(typeText)>"
            }
        } else if let initializer {
            storageDecl = " = State(wrappedValue: \(initializer.description))"
        } else {
            throw MacroExpansionErrorMessage("@State stub: cannot infer type")
        }
        let prefix = modifiers.isEmpty ? "" : "\(modifiers) "
        let valueType = try deriveValueType(
            annotation: typeText,
            initializer: initializer
        )
        return [
            """
            \(raw: prefix)var _\(raw: name)\(raw: storageDecl)
            """,
            """
            \(raw: prefix)var $\(raw: name): Binding<\(raw: valueType)> { _\(raw: name).projectedValue }
            """,
        ]
    }

    private static func deriveValueType(
        annotation: String?,
        initializer: ExprSyntax?
    ) throws -> String {
        if let annotation {
            return annotation
        }
        guard let initializer else {
            throw MacroExpansionErrorMessage("@State stub: cannot infer type")
        }
        if initializer.is(BooleanLiteralExprSyntax.self) {
            return "Bool"
        }
        if initializer.is(StringLiteralExprSyntax.self) {
            return "String"
        }
        if initializer.is(IntegerLiteralExprSyntax.self) {
            return "Int"
        }
        if initializer.is(FloatLiteralExprSyntax.self) {
            return "Double"
        }
        if let call = initializer.as(FunctionCallExprSyntax.self) {
            if let callee = call.calledExpression.as(DeclReferenceExprSyntax.self) {
                return callee.baseName.text
            }
            /*
             * Generic specialization such as `Set<AnyHashable>()`: the called
             * expression already spells the full type.
             */
            let called = call.calledExpression.trimmedDescription
            if !called.isEmpty {
                return called
            }
        }
        if let member = initializer.as(MemberAccessExprSyntax.self) {
            var base: ExprSyntax = member.base ?? ExprSyntax(member)
            while let nested = base.as(MemberAccessExprSyntax.self), let nestedBase = nested.base {
                base = nestedBase
            }
            if let ref = base.as(DeclReferenceExprSyntax.self) {
                return ref.baseName.text
            }
        }
        throw MacroExpansionErrorMessage("@State stub: cannot infer value type from initializer")
    }

    private static func bindingName(_ declaration: some DeclSyntaxProtocol) throws -> String {
        guard let variableDecl = declaration.as(VariableDeclSyntax.self),
              let binding = variableDecl.bindings.first,
              let identifier = binding.pattern.as(IdentifierPatternSyntax.self)
        else {
            throw MacroExpansionErrorMessage("@State stub: expected a simple stored property")
        }
        return identifier.identifier.text
    }
}

@main
struct SwiftUIMacrosPlugin: CompilerPlugin {
    let providingMacros: [Macro.Type] = [
        StateMacro.self
    ]
}
