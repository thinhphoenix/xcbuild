import LocalLibC

public func localLib() -> String {
    return String(cString: localLibCHello())
}
