# Compiles src\shaders\egui.hlsl and edge.hlsl into the .cso files beside them (shader model 4.0
# bytecode, the same for every graphics card). Uses d3dcompiler_47.dll, which is part of Windows,
# so no Windows SDK is needed. Run it after changing a .hlsl file and commit the .cso files.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dir = Join-Path $root 'src\shaders'

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class ShaderCompiler {
    [DllImport("d3dcompiler_47.dll", CharSet = CharSet.Ansi)]
    static extern int D3DCompile(byte[] src, UIntPtr size, string name, IntPtr defines, IntPtr include,
        string entry, string target, uint flags1, uint flags2, out IntPtr code, out IntPtr errors);
    [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate IntPtr PtrFn(IntPtr self);
    [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate UIntPtr SizeFn(IntPtr self);
    static byte[] Bytes(IntPtr blob) {
        IntPtr vtbl = Marshal.ReadIntPtr(blob);
        var ptr = (PtrFn)Marshal.GetDelegateForFunctionPointer(Marshal.ReadIntPtr(vtbl, 3 * IntPtr.Size), typeof(PtrFn));
        var size = (SizeFn)Marshal.GetDelegateForFunctionPointer(Marshal.ReadIntPtr(vtbl, 4 * IntPtr.Size), typeof(SizeFn));
        byte[] b = new byte[(int)size(blob).ToUInt32()];
        Marshal.Copy(ptr(blob), b, 0, b.Length);
        return b;
    }
    public static byte[] Compile(byte[] src, string entry, string target) {
        IntPtr code, errors;
        int hr = D3DCompile(src, (UIntPtr)src.Length, "egui", IntPtr.Zero, IntPtr.Zero, entry, target, 0, 0, out code, out errors);
        if (hr < 0) {
            string msg = errors == IntPtr.Zero ? "" : System.Text.Encoding.ASCII.GetString(Bytes(errors));
            throw new Exception("D3DCompile failed (" + hr.ToString("X") + "): " + msg);
        }
        return Bytes(code);
    }
}
"@

foreach ($job in @(@('egui.hlsl', 'vs', 'vs_4_0', 'egui_vs.cso'), @('egui.hlsl', 'ps', 'ps_4_0', 'egui_ps.cso'), @('edge.hlsl', 'vs', 'vs_4_0', 'edge_vs.cso'), @('edge.hlsl', 'ps', 'ps_4_0', 'edge_ps.cso'))) {
    $src = [System.IO.File]::ReadAllBytes((Join-Path $dir $job[0]))
    $bytes = [ShaderCompiler]::Compile($src, $job[1], $job[2])
    [System.IO.File]::WriteAllBytes((Join-Path $dir $job[3]), $bytes)
    "{0}: {1} bytes" -f $job[3], $bytes.Length
}
