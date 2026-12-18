//! Investigation : ce qu'une image révèle au-delà de ce qu'on voit.
//!
//! - `metadata` : métadonnées, indices d'IA, miniature, données cachées, empreinte ;
//! - `views` : vues d'analyse (points jaunes, spectre, bruit, niveau d'erreur JPEG, bits) ;
//! - `patterns` : zones copiées-collées et codes QR ;
//! - `injection` : injections de prompt (texte de l'image et des métadonnées).

pub mod injection;
pub mod metadata;
pub mod patterns;
pub mod views;
