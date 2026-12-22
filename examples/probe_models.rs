//! Outil de développement : charge chaque modèle ONNX avec tract et affiche ses entrées et
//! sorties (vérifie la compatibilité avant intégration). Non livré.
use tract_onnx::prelude::*;
fn main() {
    for path in std::env::args().skip(1) {
        println!("== {path}");
        match tract_onnx::onnx().model_for_path(&path) {
            Ok(m) => {
                for (i, o) in m.input_outlets().unwrap().iter().enumerate() {
                    println!("  entrée {i} {:?}: {:?}", m.node(o.node).name, m.outlet_fact(*o).unwrap());
                }
                for (i, o) in m.output_outlets().unwrap().iter().enumerate() {
                    println!("  sortie {i} {:?}: {:?}", m.node(o.node).name, m.outlet_fact(*o).unwrap());
                }
            }
            Err(e) => println!("  ÉCHEC : {e:?}"),
        }
    }
}
