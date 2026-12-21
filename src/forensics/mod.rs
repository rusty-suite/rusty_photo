//! Investigation : ce qu'une image révèle au-delà de ce qu'on voit.
//!
//! - `metadata` : métadonnées, indices d'IA, miniature, données cachées, empreinte ;
//! - `views` : vues d'analyse (points jaunes, spectre, bruit, niveau d'erreur JPEG, bits,
//!   détails pâles, sous la transparence, contours) ;
//! - `stats` : qualité JPEG, stéganographie des bits de poids faible, empreinte perceptuelle ;
//! - `patterns` : zones copiées-collées et codes QR ;
//! - `generator` : générateur d'IA probable (métadonnées, taille native, grille de 8 px) ;
//! - `injection` : injections de prompt (texte de l'image et des métadonnées).

pub mod generator;
pub mod hidden;
pub mod injection;
pub mod metadata;
pub mod noise;
pub mod patterns;
pub mod printer;
pub mod stats;
pub mod views;
pub mod watermark;
