//! Real frosted glass (trial): Windows' composition system blurs what is behind a box as strongly
//! as asked and then makes its colours richer or greyer. Windows does all the work; nothing here
//! draws or runs on a timer. Any error leaves the box with the usual glass.
//!
//! The composition system takes a description of the effect as objects that answer "which
//! Direct2D effect, with which settings and which input" (`IGraphicsEffectD2D1Interop`). Windows'
//! own helper library for that (Win2D) is not available to us, so `Effect` answers itself.
//!
//! Limit: the only brush that sees behind the window (the host backdrop brush) already comes
//! blurred by Windows, so the strength set here is added on top; 0 is Windows' own blur.

#![cfg(windows)]

use std::collections::HashSet;
use windows::core::{implement, Error, Interface, Result, GUID, HSTRING, PCWSTR};
use windows::Foundation::Collections::IIterable;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, E_NOTIMPL, E_POINTER};
use windows::Win32::Graphics::Direct2D::Common::D2D1_BORDER_MODE_HARD;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur, CLSID_D2D1Saturation, D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl, GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
};
use windows::UI::Composition::{CompositionEffectBrush, CompositionEffectFactory, CompositionEffectFactoryLoadStatus, CompositionEffectSourceParameter, Compositor};

/// The strengths that can be changed on a finished brush: "effect name.property name".
const BLUR_AMOUNT: &str = "blur.BlurAmount";
const SATURATION: &str = "sat.Saturation";

#[derive(Clone, Copy)]
enum Value {
    Float(f32),
    Whole(u32),
}

/// One Direct2D effect with one input. A property's place in `props` is its Direct2D index.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    id: GUID,
    name: &'static str,
    source: IGraphicsEffectSource,
    props: Vec<(&'static str, Value)>,
}

impl IGraphicsEffectSource_Impl for Effect_Impl {}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::from(self.name))
    }

    /// The names are fixed; Windows does not rename effects.
    fn SetName(&self, _name: &HSTRING) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }

    fn GetNamedPropertyMapping(&self, name: &PCWSTR, index: *mut u32, mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        if name.is_null() || index.is_null() || mapping.is_null() {
            return Err(E_POINTER.into());
        }
        let name = unsafe { name.to_string() }.map_err(|_| Error::from(E_INVALIDARG))?;
        let at = self.props.iter().position(|p| p.0.eq_ignore_ascii_case(&name)).ok_or_else(|| Error::from(E_INVALIDARG))?;
        unsafe {
            index.write(at as u32);
            mapping.write(GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT);
        }
        Ok(())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.props.len() as u32)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match self.props.get(index as usize).ok_or_else(|| Error::from(E_INVALIDARG))?.1 {
            Value::Float(v) => PropertyValue::CreateSingle(v),
            Value::Whole(v) => PropertyValue::CreateUInt32(v),
        }?
        .cast()
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index == 0 {
            Ok(self.source.clone())
        } else {
            Err(E_INVALIDARG.into())
        }
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
}

/// The effect (backdrop, blurred, then saturated) built once for all boxes. The values here are
/// only starting ones: each brush gets its own.
fn make_factory(c: &Compositor) -> Result<CompositionEffectFactory> {
    let backdrop: IGraphicsEffectSource = CompositionEffectSourceParameter::Create(&HSTRING::from("backdrop"))?.cast()?;
    let blur: IGraphicsEffectSource = Effect {
        id: CLSID_D2D1GaussianBlur,
        name: "blur",
        source: backdrop,
        // In Direct2D's order: standard deviation, optimisation, border mode ("hard", so that
        // the blur does not fade out along the box's edges).
        props: vec![
            ("BlurAmount", Value::Float(20.0)),
            ("Optimization", Value::Whole(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32)),
            ("BorderMode", Value::Whole(D2D1_BORDER_MODE_HARD.0 as u32)),
        ],
    }
    .into();
    let saturation: IGraphicsEffect = Effect { id: CLSID_D2D1Saturation, name: "sat", source: blur, props: vec![("Saturation", Value::Float(1.0))] }.into();
    let animatable = IIterable::<HSTRING>::try_from(vec![HSTRING::from(BLUR_AMOUNT), HSTRING::from(SATURATION)])?;
    let factory = c.CreateEffectFactoryWithProperties(&saturation, &animatable)?;
    let status = factory.LoadStatus()?;
    if status != CompositionEffectFactoryLoadStatus::Success && status != CompositionEffectFactoryLoadStatus::Pending {
        return Err(Error::new(E_FAIL, format!("load status {}", status.0)));
    }
    Ok(factory)
}

/// What is shared by all boxes with frosted glass, and which of them it did not work for.
#[derive(Default)]
pub struct Frost {
    /// None = not tried yet; Some(None) = it failed, don't try again.
    factory: Option<Option<CompositionEffectFactory>>,
    failed: HashSet<u64>,
    logged: bool,
}

impl Frost {
    /// Box `id` uses the usual glass because frosted glass did not work for it.
    pub fn failed(&self, id: u64) -> bool {
        self.failed.contains(&id)
    }

    /// Remembers a failure; only the first one is written to the log.
    pub fn fail(&mut self, id: u64, step: &str, e: &Error) {
        self.failed.insert(id);
        if !self.logged {
            self.logged = true;
            crate::storage::log_line(&format!("frosted glass: {step} {e:?}"));
        }
    }

    /// The switch is off for box `id`: switching it on again tries again.
    pub fn forget(&mut self, id: u64) {
        self.failed.remove(&id);
    }

    /// The boxes were rebuilt: try again for each.
    pub fn retry_all(&mut self) {
        self.failed.clear();
    }

    /// Sets a box's brush to `[blur amount, saturation]`, making the brush if it has none yet.
    /// On error returns the step that failed.
    pub fn brush(&mut self, c: &Compositor, brush: &mut Option<CompositionEffectBrush>, amounts: [f32; 2]) -> std::result::Result<(), (&'static str, Error)> {
        if brush.is_none() {
            let factory = match &self.factory {
                Some(f) => f.clone(),
                None => {
                    let made = make_factory(c);
                    self.factory = Some(made.as_ref().ok().cloned());
                    Some(made.map_err(|e| ("effect factory", e))?)
                }
            };
            let factory = factory.ok_or_else(|| ("effect factory", Error::from(E_FAIL)))?;
            let made = factory.CreateBrush().map_err(|e| ("brush", e))?;
            let behind = c.CreateHostBackdropBrush().map_err(|e| ("backdrop brush", e))?;
            made.SetSourceParameter(&HSTRING::from("backdrop"), &behind).map_err(|e| ("source", e))?;
            *brush = Some(made);
        }
        if let Some(b) = brush {
            let props = b.Properties().map_err(|e| ("properties", e))?;
            props.InsertScalar(&HSTRING::from(BLUR_AMOUNT), amounts[0]).map_err(|e| ("blur strength", e))?;
            props.InsertScalar(&HSTRING::from(SATURATION), amounts[1]).map_err(|e| ("colour intensity", e))?;
        }
        Ok(())
    }
}
