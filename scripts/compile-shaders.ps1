# Compiles src\shaders\egui.hlsl into src\shaders\egui_vs.cso and egui_ps.cso (shader model 4.0
# bytecode, the same for every graphics card). Uses d3dcompiler_47.dll, which is part of Windows,
# so no Windows SDK is needed. Run it after changing egui.hlsl and commit the two .cso files.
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

$src = [System.IO.File]::ReadAllBytes((Join-Path $dir 'egui.hlsl'))
foreach ($job in @(@('vs', 'vs_4_0', 'egui_vs.cso'), @('ps', 'ps_4_0', 'egui_ps.cso'))) {
    $bytes = [ShaderCompiler]::Compile($src, $job[0], $job[1])
    [System.IO.File]::WriteAllBytes((Join-Path $dir $job[2]), $bytes)
    "{0}: {1} bytes" -f $job[2], $bytes.Length
}
